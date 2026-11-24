// The step rows: a drum sound written as a row of grid steps, each on or off.
// A kit shows one row per pad, stacked on one time axis.

import { noteIndicesAtCell } from "./noteEntry";
import type { KitRow, SoundRange } from "./soundRange";
import type { Note } from "./types";

export interface Step {
  /** Grid cell index from the phrase start. */
  index: number;
  /** Start of the step, in beats. */
  startBeats: number;
  /** True when a hit starts in this step. */
  on: boolean;
  /** The velocity of the step's hit, 0 to 1. 0 when the step is off. */
  velocity: number;
}

/** Every grid step in a span of `spanBeats`, marked on where a hit on `pitch`
 *  starts. */
export function stepsOf(notes: readonly Note[], pitch: number, spanBeats: number, gridDenom: number): Step[] {
  const denom = Math.max(1, gridDenom);
  const count = Math.max(0, Math.ceil(spanBeats * denom - 1e-6));
  return Array.from({ length: count }, (_, index) => {
    const hit = noteIndicesAtCell(notes, pitch, index, denom)[0];
    const note = hit === undefined ? undefined : notes[hit];
    return { index, startBeats: index / denom, on: note !== undefined, velocity: note?.velocity ?? 0 };
  });
}

/** Set the velocity of every hit on `pitch` in step `index`. */
export function setStepVelocity(
  notes: readonly Note[],
  pitch: number,
  index: number,
  gridDenom: number,
  velocity: number,
): Note[] {
  const hits = new Set(noteIndicesAtCell(notes, pitch, index, Math.max(1, gridDenom)));
  const v = Math.max(0.01, Math.min(1, velocity));
  return notes.map((note, i) => (hits.has(i) ? { ...note, velocity: v } : note));
}

/** Turn a step on or off. Off removes every hit on `pitch` in the step. On
 *  adds one hit a grid step long. */
export function toggleStep(
  notes: readonly Note[],
  pitch: number,
  index: number,
  gridDenom: number,
  velocity: number,
): Note[] {
  const denom = Math.max(1, gridDenom);
  const hits = new Set(noteIndicesAtCell(notes, pitch, index, denom));
  if (hits.size > 0) return notes.filter((_, i) => !hits.has(i));
  // The same floor as a velocity drag: no path stores a silent hit.
  return [...notes, { pitch, start_beats: index / denom, length_beats: 1 / denom, velocity: Math.max(0.01, Math.min(1, velocity)) }];
}

/** The rows a sound shows as steps: its own row for one drum, one row per pad
 *  for a kit of sounds. Null for a sound played on the keys. */
export function stepRowsOf(range: SoundRange): KitRow[] | null {
  if (range.kind === "drum hit") return [{ pitch: range.pitch, name: range.name }];
  if (range.kind === "kit" && range.pads && range.pads.length > 0) return range.pads;
  return null;
}

/** A phrase shows as step rows when its sound has rows and every note is on
 *  one of them. A note on another row keeps the keys, so no note is hidden. */
export function fitsStepRows(range: SoundRange, notes: readonly Note[]): boolean {
  const rows = stepRowsOf(range);
  return rows != null && notes.every((n) => rows.some((row) => row.pitch === n.pitch));
}

/** A phrase shows as a step row when its sound is one drum and every note is
 *  on that drum's row. */
export function fitsStepRow(range: SoundRange, notes: readonly Note[]): range is Extract<SoundRange, { kind: "drum hit" }> {
  return range.kind === "drum hit" && fitsStepRows(range, notes);
}

/** The widest a step cell grows, in pixels. Wider cells stop reading as a
 *  row of steps. */
export const LARGEST_STEP_CELL = 48;

/** The pixels per beat the step rows use. They fill `available` pixels when
 *  the editor's zoom leaves room, with cells no wider than
 *  `LARGEST_STEP_CELL`. A closer zoom than that wins. */
export function stepRowPixelsPerBeat(available: number, totalBeats: number, gridDenom: number, zoomPixelsPerBeat: number): number {
  if (!(available > 0) || !(totalBeats > 0)) return zoomPixelsPerBeat;
  const fit = available / totalBeats;
  const largest = LARGEST_STEP_CELL * Math.max(1, gridDenom);
  return Math.max(zoomPixelsPerBeat, Math.min(fit, largest));
}

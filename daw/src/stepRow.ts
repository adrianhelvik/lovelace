// The step row: one drum sound written as a row of grid steps, each on or off.

import { noteIndicesAtCell } from "./noteEntry";
import type { SoundRange } from "./soundRange";
import type { Note } from "./types";

export interface Step {
  /** Grid cell index from the phrase start. */
  index: number;
  /** Start of the step, in beats. */
  startBeats: number;
  /** True when a hit starts in this step. */
  on: boolean;
}

/** Every grid step in a span of `spanBeats`, marked on where a hit on `pitch`
 *  starts. */
export function stepsOf(notes: readonly Note[], pitch: number, spanBeats: number, gridDenom: number): Step[] {
  const denom = Math.max(1, gridDenom);
  const count = Math.max(0, Math.ceil(spanBeats * denom - 1e-6));
  return Array.from({ length: count }, (_, index) => ({
    index,
    startBeats: index / denom,
    on: noteIndicesAtCell(notes, pitch, index, denom).length > 0,
  }));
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
  return [...notes, { pitch, start_beats: index / denom, length_beats: 1 / denom, velocity }];
}

/** A phrase shows as a step row when its sound is one drum and every note is
 *  on that drum's row. A note on another row keeps the keys, so no note is
 *  hidden. */
export function fitsStepRow(range: SoundRange, notes: readonly Note[]): range is Extract<SoundRange, { kind: "drum hit" }> {
  return range.kind === "drum hit" && notes.every((n) => n.pitch === range.pitch);
}

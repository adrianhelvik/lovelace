// How a looping clip repeats its notes, for every view that draws a clip.

import type { Clip, Note } from "./types";

const EPS = 1e-9;

/** The length of one pass of a looping clip, in beats. Null when the clip
 *  does not loop or has no notes. A clip linked to a phrase carries the
 *  phrase's length, trailing silence included. An older clip without one
 *  repeats at the smallest whole number of bars that holds all its notes. */
export function loopPeriodBeats(
  clip: Pick<Clip, "loop" | "loop_unit_beats">,
  notes: readonly Note[],
  beatsPerBar: number,
): number | null {
  if (!clip.loop || notes.length === 0) return null;
  const contentEnd = notes.reduce((end, n) => Math.max(end, n.start_beats + n.length_beats), 0);
  if (contentEnd <= EPS) return null;
  if (clip.loop_unit_beats != null && clip.loop_unit_beats > EPS) return clip.loop_unit_beats;
  return Math.max(beatsPerBar, Math.ceil(contentEnd / beatsPerBar) * beatsPerBar);
}

/** The beats inside a clip of `spanBeats` where a new pass starts. Empty when
 *  the clip plays its notes once. */
export function loopBoundaries(periodBeats: number | null, spanBeats: number): number[] {
  if (periodBeats == null || periodBeats >= spanBeats - EPS) return [];
  const out: number[] = [];
  for (let beat = periodBeats; beat < spanBeats - EPS; beat += periodBeats) out.push(beat);
  return out;
}

/** The notes of a clip across its whole length: one copy per pass, cut at
 *  the clip's end. `repeat` is true on every copy after the first pass. */
export function tileLoopedNotes<N extends Note>(
  notes: readonly N[],
  periodBeats: number | null,
  spanBeats: number,
): (N & { repeat: boolean })[] {
  if (periodBeats == null || periodBeats >= spanBeats - EPS) return notes.map((n) => ({ ...n, repeat: false }));
  const out: (N & { repeat: boolean })[] = [];
  for (let offset = 0; offset < spanBeats - EPS; offset += periodBeats) {
    for (const n of notes) {
      const start = offset + n.start_beats;
      if (start >= spanBeats - EPS) continue;
      const length = Math.min(start + n.length_beats, spanBeats) - start;
      if (length > EPS) out.push({ ...n, start_beats: start, length_beats: length, repeat: offset > 0 });
    }
  }
  return out;
}

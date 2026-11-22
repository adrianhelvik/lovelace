// How far Duplicate (⌘D) moves the copies of a note selection.

/** The note lengths a repeat can jump by, in beats, smallest first: one beat,
 *  each doubling of it that divides the bar evenly, then the bar and its
 *  doublings. In 4/4 that is 1, 2, 4, 8, 16 … beats. In 3/4 it is 1, 3, 6 …. */
function* repeatLengths(beatsPerBar: number): Generator<number> {
  const bar = Math.max(1, beatsPerBar);
  for (let beats = 1; beats < bar; beats *= 2) {
    if (bar % beats === 0) yield beats;
  }
  for (let bars = 1; ; bars *= 2) yield bar * bars;
}

/** The distance from a selection to its copy: the selection's span, from its
 *  first start to its last end, rounded up to the next beat, bar or doubling
 *  of a bar. Copies of offbeat notes stay offbeat, and a short kick on beat 1
 *  repeats on beat 2. */
export function duplicateDistance(firstStart: number, lastEnd: number, beatsPerBar: number): number {
  const span = lastEnd - firstStart;
  for (const length of repeatLengths(beatsPerBar)) {
    if (span <= length + 1e-6) return length;
  }
  throw new Error("unreachable");
}

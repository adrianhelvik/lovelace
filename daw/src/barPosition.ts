/** Ticks per beat in the transport's bar.beat.tick display. */
const TICKS_PER_BEAT = 24;

/**
 * Reads a typed position such as "5", "5.2" or "5.2.12" (bar.beat.tick, bar
 * and beat counted from 1, as `formatBBT` shows it). Returns the position in
 * beats from the song start, or null when the text is not a position.
 */
export function parseBarPosition(raw: string, beatsPerBar: number): number | null {
  const match = /^(\d+)(?:\.(\d+))?(?:\.(\d+))?$/.exec(raw.trim());
  if (!match) return null;
  const bar = parseInt(match[1]!, 10);
  const beat = match[2] ? parseInt(match[2], 10) : 1;
  const tick = match[3] ? parseInt(match[3], 10) : 0;
  if (bar < 1 || beat < 1) return null;
  return (bar - 1) * beatsPerBar + (beat - 1) + tick / TICKS_PER_BEAT;
}

/** The same bar, and the same beat inside that bar, after the bar length
 *  changed from `oldBeatsPerBar` to `newBeatsPerBar`. Positions are in beats
 *  from the song start. */
export function keepBarAndBeat(beat: number, oldBeatsPerBar: number, newBeatsPerBar: number): number {
  const bar = Math.floor(beat / oldBeatsPerBar + 1e-9);
  return bar * newBeatsPerBar + (beat - bar * oldBeatsPerBar);
}

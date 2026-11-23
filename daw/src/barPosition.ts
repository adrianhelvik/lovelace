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
  const [, barText = "", beatText, tickText] = match;
  const bar = parseInt(barText, 10);
  const beat = beatText ? parseInt(beatText, 10) : 1;
  const tick = tickText ? parseInt(tickText, 10) : 0;
  if (bar < 1 || beat < 1) return null;
  return (bar - 1) * beatsPerBar + (beat - 1) + tick / TICKS_PER_BEAT;
}

/** The same bar, and the same beat inside that bar, after the bar length
 *  changed from `oldBeatsPerBar` to `newBeatsPerBar`. Positions are in beats
 *  from the song start. When the beat does not exist in the shorter bar, the
 *  position moves to the bar's last beat, at the same point inside the beat. */
export function keepBarAndBeat(beat: number, oldBeatsPerBar: number, newBeatsPerBar: number): number {
  const bar = Math.floor(beat / oldBeatsPerBar + 1e-9);
  const inBar = beat - bar * oldBeatsPerBar;
  const lastBeat = newBeatsPerBar - 1;
  const kept = inBar < newBeatsPerBar ? inBar : lastBeat + (inBar - Math.floor(inBar));
  return bar * newBeatsPerBar + kept;
}

/** The bar (counted from 0) that contains `bars`, a position in bars from the
 *  song start. A right-click inside bar 3 is bar 3, however close to bar 4. */
export function barAt(bars: number): number {
  return Math.max(0, Math.floor(bars + 1e-9));
}

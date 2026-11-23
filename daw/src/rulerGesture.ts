/** How far, in pixels, a press on a ruler must move to count as a drag. */
export const RULER_DRAG_PX = 3;

/** The shortest loop, in bars, a drag sets with snapping off. */
const MIN_LOOP_BARS = 1 / 16;

/** The bars a ruler drag from `fromBar` to `toBar` selects. Each end goes to
 *  the grid point nearest it, `step` bars apart, so the selection starts at
 *  the grid line nearest the press. A `step` of 0 leaves the ends where they
 *  are. The selection is at least one step long. Bars count from 0. */
export function loopBarsBetween(fromBar: number, toBar: number, step = 1): [number, number] {
  const snap = (bar: number) => Math.max(0, step > 0 ? Math.round(Math.round(bar / step) * step * 1e6) / 1e6 : bar);
  let start = snap(Math.min(fromBar, toBar));
  let end = snap(Math.max(fromBar, toBar));
  const least = step > 0 ? step : MIN_LOOP_BARS;
  if (end - start < least) {
    // A short drag selects one step from the grid line nearest the press,
    // in the direction it went.
    if (toBar >= fromBar) { start = snap(fromBar); end = start + least; }
    else { end = snap(fromBar); start = Math.max(0, end - least); end = start + least; }
  }
  return [start, end];
}

/** What a press on a ruler does when it is released: a click seeks to where
 *  it was pressed, a drag sets the loop. `movedPx` is how far the pointer
 *  moved sideways. Bars count from 0. */
export function rulerRelease(downBar: number, upBar: number, movedPx: number, step = 1):
  | { kind: "seek"; bar: number }
  | { kind: "loop"; startBar: number; endBar: number } {
  if (Math.abs(movedPx) <= RULER_DRAG_PX) return { kind: "seek", bar: downBar };
  const [startBar, endBar] = loopBarsBetween(downBar, upBar, step);
  return { kind: "loop", startBar, endBar };
}

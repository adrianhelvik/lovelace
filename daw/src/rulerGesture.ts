/** How far, in pixels, a press on a ruler must move to count as a drag. */
export const RULER_DRAG_PX = 3;

/** The whole bars a ruler drag between `fromBar` and `toBar` loops. The
 *  loop covers every bar the drag touched, in either direction. */
export function loopBarsBetween(fromBar: number, toBar: number): [number, number] {
  const start = Math.floor(Math.min(fromBar, toBar));
  const end = Math.ceil(Math.max(fromBar, toBar));
  return [start, end > start ? end : start + 1];
}

/** What a press on a ruler does when it is released: a click seeks to where
 *  it was pressed, a drag sets the loop. `movedPx` is how far the pointer
 *  moved sideways. Bars count from 0. */
export function rulerRelease(downBar: number, upBar: number, movedPx: number):
  | { kind: "seek"; bar: number }
  | { kind: "loop"; startBar: number; endBar: number } {
  if (Math.abs(movedPx) <= RULER_DRAG_PX) return { kind: "seek", bar: downBar };
  const [startBar, endBar] = loopBarsBetween(downBar, upBar);
  return { kind: "loop", startBar, endBar };
}

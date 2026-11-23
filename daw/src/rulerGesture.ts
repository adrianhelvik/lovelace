/** How far, in pixels, a press on a ruler must move to count as a drag. */
export const RULER_DRAG_PX = 3;

/** The whole bars a ruler drag from `fromBar` to `toBar` loops. The bar the
 *  drag started in is always in the loop. The other end goes to the bar line
 *  nearest the pointer, so a drag that ends a little past the end of bar 8
 *  loops up to bar 8. Bars count from 0. */
export function loopBarsBetween(fromBar: number, toBar: number): [number, number] {
  const pressed = Math.floor(fromBar + 1e-9);
  if (toBar >= fromBar) return [pressed, Math.max(pressed + 1, Math.round(toBar))];
  return [Math.min(pressed, Math.round(toBar)), pressed + 1];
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

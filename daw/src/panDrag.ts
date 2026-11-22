/** Pixels of sideways drag that move pan from centre to one side. */
export const PAN_DRAG_PX = 100;
/** Holding Shift makes the drag this many times finer. */
export const PAN_FINE_FACTOR = 5;
/** Arrow keys move pan by this much. */
export const PAN_KEY_STEP = 0.05;

const clampPan = (pan: number) => Math.max(-1, Math.min(1, Math.round(pan * 100) / 100));

/** Pan after a sideways drag of `dx` pixels that began at `start`. The drag
 *  moves pan relative to where it was, so a short drag makes a small change
 *  however narrow the slider is. */
export function panAfterDrag(start: number, dx: number, fine: boolean): number {
  return clampPan(start + dx / PAN_DRAG_PX / (fine ? PAN_FINE_FACTOR : 1));
}

/** Pan after an arrow key. Home goes back to centre. */
export function panAfterKey(pan: number, key: string): number | undefined {
  if (key === "ArrowRight" || key === "ArrowUp") return clampPan(pan + PAN_KEY_STEP);
  if (key === "ArrowLeft" || key === "ArrowDown") return clampPan(pan - PAN_KEY_STEP);
  if (key === "Home") return 0;
  return undefined;
}

/** The pan as the strip shows it: "C", "L30" or "R100". */
export function panLabel(pan: number): string {
  return pan === 0 ? "C" : `${pan < 0 ? "L" : "R"}${Math.abs(pan * 100).toFixed(0)}`;
}

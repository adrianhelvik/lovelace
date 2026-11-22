/**
 * Which way a two-value drag moves: only sideways ("x"), only up and down
 * ("y"), or freely ("both"). A drag that has not moved yet has no axis.
 *
 * A drag locks to the first axis it moves on. The other value stays put
 * until the pointer has clearly moved that way too. So a drag that is mostly
 * sideways changes only the sideways value, such as a filter's cutoff.
 */
export type DragAxis = "x" | "y" | "both" | null;

/** Movement, in pixels, before a drag picks an axis. */
export const AXIS_PICK_PX = 3;
/** Movement on the other axis, in pixels, that frees it. */
export const AXIS_FREE_PX = 24;

/** The axis after a move to (`dx`, `dy`) from the press. */
export function nextDragAxis(axis: DragAxis, dx: number, dy: number): DragAxis {
  const ax = Math.abs(dx), ay = Math.abs(dy);
  let next = axis;
  if (next == null) {
    if (Math.max(ax, ay) < AXIS_PICK_PX) return null;
    next = ax >= ay ? "x" : "y";
  }
  if (next === "x" && ay >= AXIS_FREE_PX) return "both";
  if (next === "y" && ax >= AXIS_FREE_PX) return "both";
  return next;
}

/** The part of a move that `axis` lets through. */
export function lockedMove(axis: DragAxis, dx: number, dy: number): { dx: number; dy: number } {
  return {
    dx: axis === "x" || axis === "both" ? dx : 0,
    dy: axis === "y" || axis === "both" ? dy : 0,
  };
}

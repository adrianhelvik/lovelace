// Arrangement snap grid. The value is a granularity in *bars* (a 1/4-bar =
// one beat in 4/4); 0 means "no snapping". Shared by the lane (clip create),
// the clip (move/resize), and App (clip paste anchor).

export const SNAP_OPTIONS: Array<{ value: number; label: string }> = [
  { value: 0, label: "Off" },
  { value: 1, label: "1 bar" },
  { value: 0.5, label: "1/2 bar" },
  { value: 0.25, label: "1/4 bar" },
  { value: 0.125, label: "1/8 bar" },
  { value: 0.0625, label: "1/16 bar" },
];

export const DEFAULT_SNAP_BARS = 0.25;

/** Hard floor for a clip's length, in bars — used when snap is off. */
export const MIN_CLIP_BARS = 0.0625;

/** Snap `bars` to the grid. `snap <= 0` disables snapping (just clamps ≥ 0). */
export function snapToGrid(bars: number, snap: number): number {
  return snap <= 0 ? Math.max(0, bars) : Math.max(0, Math.round(bars / snap) * snap);
}

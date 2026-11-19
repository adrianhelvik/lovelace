import type { AudioPeaks } from "./types";

/** A window into a peak envelope: the fraction [start, end] (both 0..1) of the
 *  source the clip retains. */
export interface PeakWindow {
  start: number;
  end: number;
}

/** Slice a single peak lane to the retained [start, end] fraction of the source
 *  (stretched to fill the clip). Absent window → the whole lane. Mirrors the
 *  bucket math the backend uses so a trimmed clip shows just its kept material.
 *  Pure so the slice math is unit-tested without a running DAW. */
export function sliceLane(peaks: number[], window?: PeakWindow): number[] {
  if (peaks.length === 0) return peaks;
  if (!window) return peaks;
  const lo = Math.max(0, Math.min(peaks.length, Math.floor(window.start * peaks.length)));
  const hi = Math.max(lo + 1, Math.min(peaks.length, Math.ceil(window.end * peaks.length)));
  return peaks.slice(lo, hi);
}

/** Slice both lanes of a stereo (or mono) peak envelope to the same retained
 *  window, so the L and R lanes stay aligned for a trimmed clip. `right` stays
 *  `null` for a mono source. */
export function sliceWindow(peaks: AudioPeaks, window?: PeakWindow): AudioPeaks {
  return {
    left: sliceLane(peaks.left, window),
    right: peaks.right ? sliceLane(peaks.right, window) : null,
  };
}

export interface PianoRowLayoutOptions {
  minPitch: number;
  maxPitch: number;
  rowHeight: number;
  expandedPitch: number | null;
  expandedHeight: number;
}

export interface PianoRowLayout {
  /** Content-space Y coordinate of a pitch's row top. */
  pitchToY: (pitch: number) => number;
  /** Pitch occupying content-space Y, clamped to the visible piano range. */
  yToPitch: (y: number) => number;
  heightForPitch: (pitch: number) => number;
  totalHeight: number;
}

/** Maps the descending piano roll (maxPitch at Y=0) onto rows where one pitch
 * may be expanded without changing any note's pitch or the order of rows. */
export function createPianoRowLayout(options: PianoRowLayoutOptions): PianoRowLayout {
  const minPitch = Math.min(options.minPitch, options.maxPitch);
  const maxPitch = Math.max(options.minPitch, options.maxPitch);
  const rowHeight = Math.max(1, options.rowHeight);
  const expandedHeight = Math.max(1, options.expandedHeight);
  const expandedPitch = options.expandedPitch !== null
    && options.expandedPitch >= minPitch
    && options.expandedPitch <= maxPitch
    ? options.expandedPitch
    : null;
  const pitchCount = maxPitch - minPitch + 1;
  const expansionDelta = expandedPitch === null ? 0 : expandedHeight - rowHeight;
  const totalHeight = pitchCount * rowHeight + expansionDelta;

  const clampPitch = (pitch: number) => Math.max(minPitch, Math.min(maxPitch, Math.round(pitch)));
  const heightForPitch = (pitch: number) => clampPitch(pitch) === expandedPitch ? expandedHeight : rowHeight;
  const pitchToY = (pitch: number) => {
    const clamped = clampPitch(pitch);
    const baseY = (maxPitch - clamped) * rowHeight;
    return expandedPitch !== null && clamped < expandedPitch ? baseY + expansionDelta : baseY;
  };
  const yToPitch = (y: number) => {
    const clampedY = Math.max(0, Math.min(totalHeight - Number.EPSILON, Number.isFinite(y) ? y : 0));
    if (expandedPitch === null) return clampPitch(maxPitch - Math.floor(clampedY / rowHeight));
    const expandedTop = (maxPitch - expandedPitch) * rowHeight;
    const expandedBottom = expandedTop + expandedHeight;
    if (clampedY < expandedTop) return clampPitch(maxPitch - Math.floor(clampedY / rowHeight));
    if (clampedY < expandedBottom) return expandedPitch;
    return clampPitch(expandedPitch - 1 - Math.floor((clampedY - expandedBottom) / rowHeight));
  };

  return { pitchToY, yToPitch, heightForPitch, totalHeight };
}

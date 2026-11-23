// Rules for dragging clips in the arrangement: which key copies, when a drag
// commits, how a right-edge resize ends, and which lane a clip lands on.
// Clip.tsx uses them for the live preview and App.tsx for the commit, so the
// two always agree.
import { MIN_CLIP_BARS, snapToGrid } from "./snap";
import type { Session } from "./types";

export function isMacPlatform(): boolean {
  return typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform);
}

/** Cmd (Mac) or Ctrl (elsewhere) held at the start of a clip drag makes a
 *  copy. Alt is not a copy key: it moves without snapping. */
export function isCopyDrag(
  keys: { metaKey: boolean; ctrlKey: boolean },
  mac: boolean = isMacPlatform(),
): boolean {
  return mac ? keys.metaKey : keys.ctrlKey;
}

/** A clip drag commits only when the clips moved in time or to another track.
 *  A click with the copy key held therefore makes no copy. */
export function clipMoveCommits(timeDeltaBars: number, trackMoved: boolean): boolean {
  return Math.abs(timeDeltaBars) >= 1e-9 || trackMoved;
}

/** Length of a clip after its right edge was dragged to `rawEndBars`. The end
 *  snaps to the grid (unless `free`), then the length is kept between
 *  {@link MIN_CLIP_BARS} and `maxBars` (an audio clip's remaining source). */
export function resizedClipLength(opts: {
  startBars: number;
  rawEndBars: number;
  snapBars: number;
  free: boolean;
  maxBars?: number;
}): number {
  const end = opts.free ? opts.rawEndBars : snapToGrid(opts.rawEndBars, opts.snapBars);
  const length = Math.max(MIN_CLIP_BARS, end - opts.startBars);
  return opts.maxBars == null ? length : Math.min(Math.max(MIN_CLIP_BARS, opts.maxBars), length);
}

/** Start of a clip after its left edge was dragged to `rawStartBars`, with the
 *  right edge at `endBars` held. The start snaps to the grid (unless `free`),
 *  then stays between `minStartBars` (an audio clip's source start, else bar
 *  0) and {@link MIN_CLIP_BARS} before the end. */
export function trimmedClipStart(opts: {
  rawStartBars: number;
  endBars: number;
  snapBars: number;
  free: boolean;
  minStartBars?: number;
}): number {
  const wanted = opts.free ? opts.rawStartBars : snapToGrid(opts.rawStartBars, opts.snapBars);
  const lowest = Math.max(0, opts.minStartBars ?? 0);
  return Math.max(lowest, Math.min(opts.endBars - MIN_CLIP_BARS, wanted));
}

/** Positions (bars) a moved clip's edges are pulled to: the song start, the
 *  edges of every clip that is not moving, and the markers. */
export function clipMoveMagnets(session: Session, movingIds: ReadonlySet<number>): number[] {
  const magnets = [0];
  for (const track of session.tracks) {
    for (const clip of track.clips) {
      if (!movingIds.has(clip.id)) magnets.push(clip.start_bars, clip.start_bars + clip.length_bars);
    }
  }
  for (const marker of session.markers ?? []) magnets.push(marker.bar);
  return magnets;
}

/** Right-edge resize of note clips. With the clip in a multi-selection, every
 *  selected note clip changes by the same amount. Audio clips in the selection
 *  are left alone (their trim depends on their own source). */
export function resizeNoteClipsRight(
  session: Session,
  clipId: number,
  newLengthBars: number,
  selected: ReadonlySet<number>,
): Session {
  const baseLen = session.tracks.flatMap((t) => t.clips).find((c) => c.id === clipId)?.length_bars;
  if (baseLen == null) return session;
  const delta = newLengthBars - baseLen;
  const fanOut = selected.has(clipId) && selected.size > 1;
  const bpb = session.time_signature[0];
  return {
    ...session,
    tracks: session.tracks.map((t) => ({
      ...t,
      clips: t.clips.map((c) => {
        let length: number;
        if (c.id === clipId) length = Math.max(MIN_CLIP_BARS, newLengthBars);
        else if (fanOut && selected.has(c.id) && !c.audio) length = Math.max(MIN_CLIP_BARS, c.length_bars + delta);
        else return c;
        const repeat = c.pattern_id != null && length * bpb > (c.loop_unit_beats ?? Infinity) + 1e-9;
        return { ...c, length_bars: length, loop: repeat || c.loop };
      }),
    })),
  };
}

/** One track lane as drawn on screen, in client pixels. */
export interface LaneBox { trackId: number; top: number; bottom: number }

/** Reads the visible lanes (`[data-track-lane]`) under `root`, top to bottom. */
export function readLaneBoxes(root: ParentNode): LaneBox[] {
  return [...root.querySelectorAll<HTMLElement>("[data-track-lane]")]
    .map((el) => {
      const rect = el.getBoundingClientRect();
      return { trackId: Number(el.dataset.trackLane), top: rect.top, bottom: rect.bottom };
    })
    .sort((a, b) => a.top - b.top);
}

/** The lane under `y`. Between two lanes, or above or below all of them, the
 *  nearest lane. */
export function laneAtY(lanes: readonly LaneBox[], y: number): LaneBox | null {
  let best: LaneBox | null = null;
  let bestDistance = Infinity;
  for (const lane of lanes) {
    const distance = y < lane.top ? lane.top - y : y > lane.bottom ? y - lane.bottom : 0;
    if (distance < bestDistance) { best = lane; bestDistance = distance; }
  }
  return best;
}

/** Where a dragged clip's track goes, and how far down (px) its ghost moves. */
export interface LaneMove { trackId: number; offsetPx: number }

/** Destinations for every track that holds a dragged clip, when the anchor
 *  clip moves from `anchorTrackId` to the lane `targetTrackId`. Each track
 *  moves by the same number of visible lanes. A track whose destination is
 *  off the screen order or refuses clips (`canReceive`) stays where it is. */
export function clipLaneMoves(
  lanes: readonly LaneBox[],
  anchorTrackId: number,
  targetTrackId: number,
  sourceTrackIds: Iterable<number>,
  canReceive: (trackId: number) => boolean,
): Map<number, LaneMove> {
  const index = (trackId: number) => lanes.findIndex((lane) => lane.trackId === trackId);
  const anchor = index(anchorTrackId);
  const target = index(targetTrackId);
  const laneDelta = anchor < 0 || target < 0 ? 0 : target - anchor;
  const moves = new Map<number, LaneMove>();
  for (const trackId of sourceTrackIds) {
    const from = index(trackId);
    const fromLane = lanes[from];
    const to = lanes[from + laneDelta];
    const stays = laneDelta === 0 || !fromLane || !to || !canReceive(to.trackId);
    moves.set(trackId, stays
      ? { trackId, offsetPx: 0 }
      : { trackId: to.trackId, offsetPx: to.top - fromLane.top });
  }
  return moves;
}

/** Destinations for a keyboard nudge of `dLanes` lanes (up is negative). The
 *  clips move by visible lanes, in screen order, and the whole group stays
 *  inside the lanes on screen. */
export function nudgeLaneMoves(
  lanes: readonly LaneBox[],
  sourceTrackIds: Iterable<number>,
  dLanes: number,
  canReceive: (trackId: number) => boolean,
): Map<number, LaneMove> {
  const sources = [...sourceTrackIds];
  const indices = sources.map((trackId) => lanes.findIndex((lane) => lane.trackId === trackId)).filter((i) => i >= 0);
  const applied = Math.max(-Math.min(...indices), Math.min(dLanes, lanes.length - 1 - Math.max(...indices)));
  const [first = -1] = indices;
  const anchor = lanes[first];
  const target = lanes[first + applied];
  if (!anchor || !target) return new Map(sources.map((trackId) => [trackId, { trackId, offsetPx: 0 }]));
  return clipLaneMoves(lanes, anchor.trackId, target.trackId, sources, canReceive);
}

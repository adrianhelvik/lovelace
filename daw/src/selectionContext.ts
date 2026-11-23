import { single } from "./lists";
import type { Session } from "./types";

export interface ClipSelectionContext {
  trackIds: number[];
  browserTargetTrackId: number | null;
}

/** Derive the parent-track context for a clip selection in session order.
 * A browser mutation is safe only when every selected clip belongs to the
 * same track; cross-track selections deliberately have no implicit target. */
export function contextForClipSelection(
  session: Session,
  clipIds: ReadonlySet<number>,
): ClipSelectionContext {
  const trackIds = session.tracks
    .filter((track) => track.clips.some((clip) => clipIds.has(clip.id)))
    .map((track) => track.id);

  return {
    trackIds,
    browserTargetTrackId: single(trackIds) ?? null,
  };
}

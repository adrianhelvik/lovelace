import type { Note, Session } from "./types";
import { propagatePatternNotes, updateClipInSession } from "./sessionEdit";

/** Edit each selected linked pattern once and propagate to every instance. */
export function transformTrackNotes(session: Session, trackId: number, clipIds: ReadonlySet<number>, transform: (note: Note) => Note): Session {
  let next = session;
  const seenPatterns = new Set<number>();
  const clips = session.tracks.find((t) => t.id === trackId)?.clips ?? [];
  for (const clip of clips) {
    if (!clipIds.has(clip.id) || clip.audio || clip.notes.length === 0) continue;
    if (clip.pattern_id != null && seenPatterns.has(clip.pattern_id)) continue;
    const notes = clip.notes.map(transform);
    next = updateClipInSession(next, clip.id, { ...clip, notes });
    if (clip.pattern_id != null) {
      seenPatterns.add(clip.pattern_id);
      next = propagatePatternNotes(next, clip.pattern_id, notes);
    }
  }
  return next;
}


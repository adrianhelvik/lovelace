import type { Session } from "./types";

/** Where a new phrase for a sound goes in a song: on the first track that
 *  already plays that sound, at the first whole bar after its last clip.
 *  Undefined when no track plays it, or when every such track is locked.
 *  A track plays a sound when one of its clips uses a phrase of that sound. */
export function placeForNewPhrase(session: Session, instrumentId: number): { trackId: number; startBars: number } | undefined {
  const soundOf = new Map((session.patterns ?? []).map((phrase) => [phrase.id, phrase.instrument_id]));
  const track = session.tracks.find((candidate) => !candidate.is_group && !candidate.locked
    && candidate.clips.some((clip) => clip.pattern_id != null && soundOf.get(clip.pattern_id) === instrumentId));
  if (!track) return undefined;
  const end = Math.max(0, ...track.clips.map((clip) => clip.start_bars + clip.length_bars));
  return { trackId: track.id, startBars: Math.ceil(end - 1e-9) };
}

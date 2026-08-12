import type { Session, Track } from "./types";

export function nextId(existing: readonly number[]): number {
  return existing.length === 0 ? 1 : Math.max(...existing) + 1;
}

export interface AddedInstrumentTrack {
  session: Session;
  trackId: number;
  clipId: number;
}

/** Add the smallest useful instrument workspace: one selected destination and
 * one empty one-bar clip. Sound browsing and note entry can begin immediately;
 * naming, routing, and arrangement structure remain optional. */
export function appendInstrumentTrack(
  session: Session,
  instrument: string,
): AddedInstrumentTrack {
  const trackId = nextId(session.tracks.map((track) => track.id));
  const clipId = nextId(
    session.tracks.flatMap((track) => track.clips.map((clip) => clip.id)),
  );
  const track: Track = {
    id: trackId,
    name: `track ${trackId}`,
    instrument,
    clips: [
      {
        id: clipId,
        start_bars: 0,
        length_bars: 1,
        notes: [],
      },
    ],
  };

  return {
    session: { ...session, tracks: [...session.tracks, track] },
    trackId,
    clipId,
  };
}

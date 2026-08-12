import type { Session, Track } from "./types";

export function nextId(existing: readonly number[]): number {
  return existing.length === 0 ? 1 : Math.max(...existing) + 1;
}

export interface AddedInstrumentTrack {
  session: Session;
  trackId: number;
  clipId: number;
}

export interface StartedInstrumentSketch extends AddedInstrumentTrack {
  loopRegion: [startBeat: number, endBeat: number];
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

/** Begin the blank-project instrument journey with every piece of immediate
 * composing context: one destination, one editable bar, and that bar already
 * armed as the transport loop. Ordinary later track additions deliberately
 * keep using `appendInstrumentTrack` so they do not replace the user's loop. */
export function startInstrumentSketch(
  session: Session,
  instrument: string,
): StartedInstrumentSketch {
  const added = appendInstrumentTrack(session, instrument);
  const clip = added.session.tracks
    .find((track) => track.id === added.trackId)
    ?.clips.find((candidate) => candidate.id === added.clipId);
  if (!clip) throw new Error("starter clip was not created");

  const beatsPerBar = Math.max(1, session.time_signature[0]);
  return {
    ...added,
    loopRegion: [
      clip.start_bars * beatsPerBar,
      (clip.start_bars + clip.length_bars) * beatsPerBar,
    ],
  };
}

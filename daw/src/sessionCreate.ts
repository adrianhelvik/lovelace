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

export interface InstrumentTrackOptions {
  startBars?: number;
  name?: string;
  drumView?: boolean;
  icon?: string;
}

export interface AddedAudioTrack {
  session: Session;
  trackId: number;
}

/** Add the smallest useful instrument workspace: one selected destination and
 * one empty one-bar clip. Sound browsing and note entry can begin immediately;
 * naming, routing, and arrangement structure remain optional. */
export function appendInstrumentTrack(
  session: Session,
  instrument: string,
  options: InstrumentTrackOptions = {},
): AddedInstrumentTrack {
  const trackId = nextId(session.tracks.map((track) => track.id));
  const clipId = nextId(
    session.tracks.flatMap((track) => track.clips.map((clip) => clip.id)),
  );
  const track: Track = {
    id: trackId,
    name: options.name ?? `track ${trackId}`,
    instrument,
    drum_view: options.drumView || undefined,
    icon: options.icon,
    clips: [
      {
        id: clipId,
        start_bars: Math.max(0, options.startBars ?? 0),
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

/** A focused first drum voice. The persisted drum-view flag opens labelled
 * lanes and step entry immediately; the sound remains an honest kick voice
 * until Lovelace grows a real multi-pad drum-rack model. */
export function appendDrumTrack(
  session: Session,
  startBars = 0,
): AddedInstrumentTrack {
  return appendInstrumentTrack(session, "kick(0.55)", {
    startBars,
    name: "Drums",
    drumView: true,
    icon: "🥁",
  });
}

/** Create an empty capture destination. Its silent placeholder synth keeps the
 * current Session/schema valid; once recording lands, audio clips own playback
 * and flow through this track's ordinary strip, effects, sends, and buses. */
export function appendAudioTrack(session: Session): AddedAudioTrack {
  const trackId = nextId(session.tracks.map((track) => track.id));
  const track: Track = {
    id: trackId,
    name: `Audio ${trackId}`,
    instrument: "sine(@pitch) -> volume(0)",
    clips: [],
    icon: "●",
  };
  return {
    session: { ...session, tracks: [...session.tracks, track] },
    trackId,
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

import { GM_KIT, printKit } from "./kit";
import { newTrackName, soundName } from "./trackNames";
import type { Session, Track } from "./types";

export function nextId(existing: readonly number[]): number {
  return existing.length === 0 ? 1 : Math.max(...existing) + 1;
}

/** Length in bars of a new, empty melodic phrase. */
export const NEW_PHRASE_BARS = 4;
/** Length in bars of a new, empty drum phrase: one bar of steps that loops. */
export const NEW_DRUM_PHRASE_BARS = 1;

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
  lengthBars?: number;
}

export interface AddedAudioTrack {
  session: Session;
  trackId: number;
}

/** Add the smallest useful instrument workspace: one selected destination and
 * one empty clip. Sound browsing and note entry can begin immediately;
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
    name: options.name ?? newTrackName(session.tracks, soundName(instrument)),
    instrument,
    drum_view: options.drumView || undefined,
    icon: options.icon,
    clips: [
      {
        id: clipId,
        start_bars: Math.max(0, options.startBars ?? 0),
        length_bars: options.lengthBars ?? NEW_PHRASE_BARS,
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

/** Add a track that plays `instrument`, named after the sound, with no
 *  phrase yet. */
export function appendSoundTrack(session: Session, instrument: string, name?: string): AddedAudioTrack {
  const trackId = nextId(session.tracks.map((track) => track.id));
  const track: Track = {
    id: trackId,
    name: newTrackName(session.tracks, name?.trim() || soundName(instrument)),
    instrument,
    clips: [],
  };
  return { session: { ...session, tracks: [...session.tracks, track] }, trackId };
}

/** A focused first beat workspace: a kit of pads, one pad per row of the
 * drum view. The GM kit unless another kit is given. */
export function appendDrumTrack(
  session: Session,
  startBars = 0,
  kit: { expression: string; name?: string } = { expression: printKit(GM_KIT) },
): AddedInstrumentTrack {
  return appendInstrumentTrack(session, kit.expression, {
    name: newTrackName(session.tracks, kit.name ?? "Drums"),
    startBars,
    drumView: true,
    icon: "🥁",
    lengthBars: NEW_DRUM_PHRASE_BARS,
  });
}

/** Create an empty capture destination. Its silent placeholder synth keeps the
 * current Session/schema valid; once recording lands, audio clips own playback
 * and flow through this track's ordinary strip, effects, sends, and buses. */
export function appendAudioTrack(session: Session): AddedAudioTrack {
  const trackId = nextId(session.tracks.map((track) => track.id));
  const track: Track = {
    id: trackId,
    name: newTrackName(session.tracks, "Audio"),
    instrument: "sine(@pitch) -> amp(0)",
    clips: [],
    icon: "●",
  };
  return {
    session: { ...session, tracks: [...session.tracks, track] },
    trackId,
  };
}

/** Begin the blank-project instrument journey with every piece of immediate
 * composing context: one destination, one empty clip, and that clip already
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

/** Why the user cannot add clips to `track`, or null when they can. Disabled
 *  menu items show this text. */
export function clipAddBlockedReason(track: Track | undefined): string | null {
  if (track?.locked) return "Track is locked";
  return null;
}

/** Adds an empty clip to `trackId` at `startBars`. The clip stops where the
 *  next clip on the track starts, but is never shorter than one bar. Returns
 *  null when the track does not exist or takes no new clips. */
export function addEmptyClip(
  session: Session,
  trackId: number,
  startBars: number,
): { session: Session; clipId: number } | null {
  const track = session.tracks.find((t) => t.id === trackId);
  if (!track || clipAddBlockedReason(track) != null) return null;
  const clipId = nextId(session.tracks.flatMap((t) => t.clips.map((c) => c.id)));
  const wanted = track.drum_view ? NEW_DRUM_PHRASE_BARS : NEW_PHRASE_BARS;
  const nextStart = Math.min(...track.clips.map((c) => c.start_bars).filter((start) => start > startBars + 1e-9));
  const lengthBars = Math.max(1, Math.min(wanted, nextStart - startBars));
  const tracks = session.tracks.map((t) =>
    t.id === trackId
      ? { ...t, clips: [...t.clips, { id: clipId, start_bars: startBars, length_bars: lengthBars, notes: [] }] }
      : t,
  );
  return { session: { ...session, tracks }, clipId };
}

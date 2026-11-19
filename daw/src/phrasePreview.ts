import type { Clip, Session, Track } from "./types";
import { getPhraseInstrument } from "./phraseWorkspace";
import { nextId } from "./sessionCreate";

/** The session that plays one phrase or clip by itself. The clip sits alone
 *  at bar 0 on the track at `trackIdx`, or on a new track when `trackIdx`
 *  names none. The track uses the phrase's sound when it has one. A clip that
 *  holds audio keeps its `audio` text, so the file plays. */
export function phrasePreviewSession(current: Session, clip: Clip, trackIdx: number): { session: Session; trackId: number } {
  const sound = clip.pattern_id == null ? undefined : getPhraseInstrument(current, clip.pattern_id);
  const original = current.tracks[trackIdx];
  const trackId = original?.id ?? nextId(current.tracks.map((track) => track.id));
  const track: Track = { ...(original ?? { id: trackId, name: clip.name ?? "Phrase", clips: [] }),
    instrument: sound?.expression ?? original?.instrument ?? "sine(@pitch)",
    source_synth: sound ? undefined : original?.source_synth,
    drum_view: sound ? sound.kind === "drums" : original?.drum_view,
    clips: [{ ...clip, id: 1, pattern_id: undefined, start_bars: 0 }], muted: false, solo: false };
  return { trackId, session: { ...current, tracks: original
    ? current.tracks.map((candidate) => candidate.id === trackId ? track : candidate)
    : [...current.tracks, track] } };
}

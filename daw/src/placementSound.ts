import type { Session } from "./types";
import { assignPhraseInstrument, createPhraseVariation } from "./phraseWorkspace";

export function assignPlacementSound(session: Session, clipId: number, instrumentId: number, scope: "placement" | "shared"):
  { session: Session; phraseId: number } | null {
  const track = session.tracks.find((candidate) => candidate.clips.some((clip) => clip.id === clipId));
  const clip = track?.clips.find((candidate) => candidate.id === clipId);
  if (!track || track.locked || clip?.locked || clip?.audio || clip?.pattern_id == null) return null;
  if (!session.instruments?.some((instrument) => instrument.id === instrumentId)) return null;
  if (scope === "shared") return { session: assignPhraseInstrument(session, clip.pattern_id, instrumentId).session, phraseId: clip.pattern_id };
  const variation = createPhraseVariation(session, clip.pattern_id);
  if (variation.phraseId == null) return null;
  const rewired = { ...variation.session, tracks: variation.session.tracks.map((candidate) => ({ ...candidate,
    clips: candidate.clips.map((item) => item.id === clipId ? { ...item, pattern_id: variation.phraseId } : item),
  })) };
  return { session: assignPhraseInstrument(rewired, variation.phraseId, instrumentId).session, phraseId: variation.phraseId };
}

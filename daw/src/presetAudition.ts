import type { EffectSpec, Note, Session, Track } from "./types";
import { applyTrackEffects } from "./sessionEdit";

export interface PresetAudition {
  session: Session;
  notes: Note[];
  maxBeats: number;
  fallbackPitch: number;
}

function trackPhrase(track: Track, beatsPerBar: number) {
  const clip = [...track.clips]
    .filter((candidate) => candidate.audio == null)
    .sort(
      (left, right) =>
        left.start_bars - right.start_bars || left.id - right.id,
    )
    .find((candidate) => candidate.notes.length > 0);
  const notes = clip?.notes ?? [];
  return {
    notes,
    maxBeats: Math.min(
      8,
      Math.max(beatsPerBar, (clip?.length_bars ?? 1) * beatsPerBar),
    ),
    fallbackPitch:
      notes.find((note) => Number.isFinite(note.pitch))?.pitch ?? 60,
  };
}

/** Build an isolated sound-preview session without touching project state. */
export function preparePresetAudition(
  session: Session,
  trackId: number,
  instrument: string,
): PresetAudition | null {
  const track = session.tracks.find((candidate) => candidate.id === trackId);
  if (!track) return null;
  const phrase = trackPhrase(track, Math.max(1, session.time_signature[0]));

  return {
    session: {
      ...session,
      tracks: session.tracks.map((candidate) =>
        candidate.id === trackId ? { ...candidate, instrument } : candidate,
      ),
    },
    ...phrase,
  };
}

/** Append effects inside an isolated preview Session. The canonical project
 * and its chain references remain untouched until the Browser commit action. */
export function prepareEffectAudition(
  session: Session,
  trackId: number,
  additions: readonly EffectSpec[],
): PresetAudition | null {
  const track = session.tracks.find((candidate) => candidate.id === trackId);
  if (!track) return null;
  const phrase = trackPhrase(track, Math.max(1, session.time_signature[0]));

  const effects = [
    ...(track.effects ?? []),
    ...structuredClone(additions),
  ];

  return {
    session: applyTrackEffects(session, trackId, effects),
    ...phrase,
  };
}

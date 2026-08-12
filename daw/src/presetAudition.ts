import type { EffectSpec, Session, Track } from "./types";
import { applyTrackEffects } from "./sessionEdit";

export interface PresetAudition {
  session: Session;
  pitch: number;
}

function representativePitch(track: Track): number {
  return (
    track.clips
      .flatMap((clip) => clip.notes ?? [])
      .find((note) => Number.isFinite(note.pitch))?.pitch ?? 60
  );
}

/** Build an isolated sound-preview session without touching project state. */
export function preparePresetAudition(
  session: Session,
  trackId: number,
  instrument: string,
): PresetAudition | null {
  const track = session.tracks.find((candidate) => candidate.id === trackId);
  if (!track) return null;

  return {
    session: {
      ...session,
      tracks: session.tracks.map((candidate) =>
        candidate.id === trackId ? { ...candidate, instrument } : candidate,
      ),
    },
    // Existing material makes comparison relevant; C4 keeps an empty starter
    // track immediately audible.
    pitch: representativePitch(track),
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

  const effects = [
    ...(track.effects ?? []),
    ...structuredClone(additions),
  ];

  return {
    session: applyTrackEffects(session, trackId, effects),
    pitch: representativePitch(track),
  };
}

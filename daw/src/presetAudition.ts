import type { Session } from "./types";

export interface PresetAudition {
  session: Session;
  pitch: number;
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
    pitch:
      track.clips
        .flatMap((clip) => clip.notes ?? [])
        .find((note) => Number.isFinite(note.pitch))?.pitch ?? 60,
  };
}

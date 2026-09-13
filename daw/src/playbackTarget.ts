import type { ProjectDocument } from "./types";

export type PlaybackTarget = { kind: "phrase" | "song"; id: number };

/** Preserve an explicit target across incidental layout changes. Entering a
 * song explicitly sets a song target at the navigation boundary. */
export function resolvePlaybackTarget(project: ProjectDocument | null, activeSongId: number | null, requested: PlaybackTarget | null): PlaybackTarget | null {
  if (!project) return null;
  if (requested?.kind === "phrase" && project.patterns.some((phrase) => phrase.id === requested.id)) return requested;
  if (requested?.kind === "song" && project.songs.some((song) => song.id === requested.id)) return requested;
  const song = project.songs.find((song) => song.id === activeSongId) ?? project.songs[0];
  return song ? { kind: "song", id: song.id } : null;
}

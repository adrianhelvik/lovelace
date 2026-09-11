import type { ProjectDocument } from "./types";

export type PlaybackTarget = { kind: "phrase" | "song"; id: number };

/** Layout is intentionally absent: opening a panel must not retarget Space. */
export function resolvePlaybackTarget(project: ProjectDocument | null, activeSongId: number | null, requested: PlaybackTarget | null): PlaybackTarget | null {
  if (!project) return null;
  if (requested?.kind === "phrase" && project.patterns.some((phrase) => phrase.id === requested.id)) return requested;
  if (requested?.kind === "song" && project.songs.some((song) => song.id === requested.id)) return requested;
  const song = project.songs.find((song) => song.id === activeSongId) ?? project.songs[0];
  return song ? { kind: "song", id: song.id } : null;
}

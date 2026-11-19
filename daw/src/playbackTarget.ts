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

/** The message for Play on a song with no clip in any track, or null when the
 *  song has something to play. */
export function emptySongMessage(session: { tracks: readonly { clips: readonly unknown[] }[] }, songName: string): string | null {
  if (session.tracks.some((track) => track.clips.length > 0)) return null;
  return `"${songName}" has nothing to play yet. Drop an audio file or a phrase on it, then press Play.`;
}

export function sameTarget(a: PlaybackTarget | null, b: PlaybackTarget | null): boolean {
  return a === b || (a != null && b != null && a.kind === b.kind && a.id === b.id);
}

/** The message for a target that left the project, for example after an undo. */
export function targetGoneMessage(goneName: string, fallbackName: string): string {
  return `Since "${goneName}" is gone, Play now plays "${fallbackName}".`;
}

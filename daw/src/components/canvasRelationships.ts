import type { ProjectDocument, SongDocument } from "../types";

export interface CanvasRelationshipState {
  phraseIds: ReadonlySet<number>;
  songIds: ReadonlySet<number>;
  instrumentIds: ReadonlySet<number>;
}

/** Relationships worth emphasizing for the current selection. Kept pure so overview rendering stays declarative. */
export function canvasRelationships(
  project: ProjectDocument | undefined,
  phrases: ReadonlyArray<{ id: number; instrument_id?: number }>,
  selectedPhraseId?: number | null,
  activeSongId?: number | null,
): CanvasRelationshipState {
  const phraseIds = new Set<number>();
  const songIds = new Set<number>();
  const instrumentIds = new Set<number>();
  const result = { phraseIds, songIds, instrumentIds };
  const songs = project?.songs ?? [];
  if (selectedPhraseId != null) {
    result.phraseIds.add(selectedPhraseId);
    for (const song of songs) {
      if (song.tracks.some((track) => track.clips.some((clip) => clip.pattern_id === selectedPhraseId))) result.songIds.add(song.id);
    }
  } else if (activeSongId != null) {
    result.songIds.add(activeSongId);
    const song = songs.find(({ id }) => id === activeSongId);
    for (const track of song?.tracks ?? []) for (const clip of track.clips) if (clip.pattern_id != null) result.phraseIds.add(clip.pattern_id);
  }
  for (const phrase of phrases) if (result.phraseIds.has(phrase.id) && phrase.instrument_id != null) result.instrumentIds.add(phrase.instrument_id);
  return result;
}

export function songUsesPhrase(song: SongDocument, phraseId: number): boolean {
  return song.tracks.some((track) => track.clips.some((clip) => clip.pattern_id === phraseId));
}

export function isCanvasOverview(zoom: number): boolean {
  return zoom < .55;
}

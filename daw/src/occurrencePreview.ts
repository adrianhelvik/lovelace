import type { Clip, ProjectDocument, Session, Track } from "./types";
import type { PlacementSource } from "./canvasPlacements";
import { normalizeProjectDocument, projectSongSession } from "./projectDocument";

export interface OccurrencePreview {
  session: Session;
  trackId: number;
  phraseId: number | null;
  /** What the user calls this occurrence: its phrase name, else its own or its track's name. */
  name: string;
  lengthBeats: number;
}

/** Build one native scheduled-preview candidate while keeping its source routing. */
export function occurrencePreview(projectInput: ProjectDocument, source: PlacementSource, fallbackSongId: number | null): OccurrencePreview | null {
  const project = normalizeProjectDocument(projectInput);
  const loose = source.kind === "loose" ? project.loose_placements?.find(({ id }) => id === source.id) : undefined;
  const songId = source.kind === "song" ? source.songId : loose?.source_song_id ?? fallbackSongId;
  const song = project.songs.find(({ id }) => id === songId) ?? project.songs[0];
  if (!song) return null;
  const session = projectSongSession(project, song.id);
  if (!session) return null;
  const sourceTrackId = source.kind === "song" ? source.trackId : loose?.source_track_id;
  const track = sourceTrackId == null ? undefined : session.tracks.find(({ id }) => id === sourceTrackId);
  if (sourceTrackId != null && !track) return null;
  const clip = source.kind === "song" ? track?.clips.find(({ id }) => id === source.clipId) : loose?.clip;
  if (!clip) return null;
  const pattern = clip.pattern_id == null ? undefined : project.patterns.find(({ id }) => id === clip.pattern_id);
  if (clip.pattern_id != null && !pattern) return null;
  if (!track && !pattern) return null;
  const sourceMeter = source.kind === "song" ? song.time_signature[0] : loose!.beats_per_bar;
  const targetMeter = song.time_signature[0];
  if (!Number.isFinite(sourceMeter) || sourceMeter <= 0 || !Number.isFinite(targetMeter) || targetMeter <= 0) return null;
  const previewClip: Clip = { ...clip, id: 1, start_bars: 0, length_bars: clip.length_bars * sourceMeter / targetMeter,
    notes: pattern?.notes ?? clip.notes, audio: pattern?.audio ?? clip.audio, muted: false };
  const instrument = pattern?.instrument_id == null ? undefined : project.instruments.find(({ id }) => id === pattern.instrument_id);
  if (!track && !previewClip.audio && !instrument) return null;
  const previewTrackId = track?.id ?? Math.max(0, ...session.tracks.map(({ id }) => id)) + 1;
  const previewTrack: Track = track ? { ...track, clips: [previewClip], muted: false, solo: false } : {
    id: previewTrackId, name: clip.name ?? pattern?.name ?? "Region", instrument: instrument?.expression ?? "sine(@pitch)",
    clips: [previewClip], muted: false, solo: false,
  };
  const tracks = track ? session.tracks.map((candidate) => candidate.id === track.id ? previewTrack : candidate) : [...session.tracks, previewTrack];
  // Native phrase preview isolates the clip and clears the song tempo map.
  // Start that isolated candidate at the tempo active under the occurrence.
  const bpm = source.kind === "song" ? (song.tempo_changes ?? []).filter((change) => change.bar <= clip.start_bars)
    .sort((a, b) => b.bar - a.bar)[0]?.bpm ?? song.bpm : song.bpm;
  return { session: { ...session, bpm, tracks }, trackId: previewTrackId, phraseId: clip.pattern_id ?? null,
    name: pattern?.name ?? clip.name ?? previewTrack.name, lengthBeats: previewClip.length_bars * targetMeter };
}

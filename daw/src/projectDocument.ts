import type {
  Pattern,
  ProjectDocument,
  Session,
  SongDocument,
} from "./types";
import { normalizePhraseWorkspace } from "./phraseWorkspace";

export interface CanvasPosition { x: number; y: number }

export interface ProjectValidationIssue {
  kind: "duplicate_song_id" | "invalid_next_song_id" | "dangling_pattern" | "dangling_instrument" | "dangling_effect_chain";
  songId?: number;
  trackId?: number;
  clipId?: number;
  patternId?: number;
  instrumentId?: number;
  effectChainId?: number;
}

const songName = (session: Session): string =>
  session.preserved?.song_name ?? session.title ?? "Song 1";

function songFromSession(session: Session, id: number, name: string, canvasPosition: CanvasPosition): SongDocument {
  const {
    patterns: _patterns,
    instruments: _instruments,
    imports: _imports,
    graph_synths: _graphs,
    title: _title,
    author: _author,
    notes: _notes,
    ...local
  } = session;
  return { ...local, id, name, canvas_position: canvasPosition };
}

function refreshPlacementCaches(session: Session): Session {
  const byId = new Map((session.patterns ?? []).map((phrase) => [phrase.id, phrase]));
  let changed = false;
  const tracks = session.tracks.map((track) => {
    let trackChanged = false;
    const clips = track.clips.map((clip) => {
      const phrase = clip.pattern_id == null ? undefined : byId.get(clip.pattern_id);
      if (!phrase) return clip;
      const name = clip.name == null ? phrase.name : clip.name;
      if (clip.notes === phrase.notes && clip.audio === phrase.audio
        && clip.loop_unit_beats === phrase.length_beats && clip.name === name) return clip;
      changed = true;
      trackChanged = true;
      return { ...clip, notes: phrase.notes, audio: phrase.audio, loop_unit_beats: phrase.length_beats, name };
    });
    return trackChanged ? { ...track, clips } : track;
  });
  return changed ? { ...session, tracks } : session;
}

export function migrateSessionToProject(legacySession: Session): ProjectDocument {
  const session = normalizePhraseWorkspace(legacySession);
  const phrasePositions = (session.patterns ?? []).map((phrase, index) => phrase.canvas_position ?? {
    x: 52 + (index % 4) * 236,
    y: 48 + Math.floor(index / 4) * 154,
  });
  const songCanvasPosition = phrasePositions.length === 0 ? { x: 0, y: 0 } : {
    x: Math.min(...phrasePositions.map(({ x }) => x)),
    y: Math.max(...phrasePositions.map(({ y }) => y + 126)) + 28,
  };
  return normalizeProjectDocument({
    schema_version: 2,
    title: session.title,
    author: session.author,
    notes: session.notes,
    patterns: session.patterns ?? [],
    instruments: session.instruments ?? [],
    imports: session.imports ?? [],
    graph_synths: session.graph_synths ?? [],
    songs: [songFromSession(session, 1, songName(session), songCanvasPosition)],
    next_song_id: 2,
  });
}

export function normalizeProjectDocument(project: ProjectDocument): ProjectDocument {
  const maxSongId = project.songs.reduce((max, song) => Math.max(max, song.id), 0);
  const nextSongId = Math.max(project.next_song_id, maxSongId + 1);
  let changed = nextSongId !== project.next_song_id;
  const songs = project.songs.map((song, index) => {
    const name = song.name || `Song ${index + 1}`;
    const position = song.canvas_position ?? { x: index * 240, y: 0 };
    if (name === song.name && position === song.canvas_position) return song;
    changed = true;
    return { ...song, name, canvas_position: position };
  });
  let normalized = changed ? { ...project, songs, next_song_id: nextSongId } : project;

  // Native v1 migration deliberately wraps the old song without manufacturing
  // phrase assets. Upgrade every song here against one evolving global asset
  // pool so independently-authored clips never collide on their new phrase id.
  for (const song of normalized.songs) {
    const raw = sessionFromSong(normalized, song);
    const workspace = normalizePhraseWorkspace(raw);
    const canonical = refreshPlacementCaches(workspace);
    if (workspace !== raw || canonical !== workspace) {
      normalized = commitSongSession(normalized, song.id, canonical);
    }
  }
  if (normalized.loose_placements == null) {
    const used = new Set(normalized.songs.flatMap((song) => song.tracks.flatMap((track) => track.clips.map((clip) => clip.pattern_id))));
    const cards = normalized.patterns.filter((pattern) => !used.has(pattern.id)).map((pattern, index) => ({
      id: index + 1,
      canvas_position: pattern.canvas_position ?? { x: 52 + (index % 4) * 236, y: 48 + Math.floor(index / 4) * 154 },
      beats_per_bar: 4,
      clip: { id: index + 1, start_bars: 0, length_bars: Math.max(0.25, pattern.length_beats / 4),
        notes: pattern.notes, pattern_id: pattern.id, loop_unit_beats: pattern.length_beats, name: pattern.name, audio: pattern.audio },
    }));
    // Older song cards were much narrower. Separate only overlapping song
    // rectangles once during migration, retaining intentional explicit layouts.
    const occupied = cards.map(({ canvas_position: pos }) => ({ x: pos.x, y: pos.y, width: 220, height: 126 }));
    const songs = normalized.songs.map((song) => {
      const width = Math.max(800, ...song.tracks.flatMap((track) => track.clips.map((clip) => 240 + (clip.start_bars + clip.length_bars) * 48)));
      const height = Math.max(304, 64 + song.tracks.length * 64, ...song.tracks.flatMap((track) => track.clips.map((clip) => (clip.canvas_y ?? 0) + 96)));
      let { x, y } = song.canvas_position;
      while (occupied.some((other) => x < other.x + other.width && x + width > other.x && y < other.y + other.height && y + height > other.y)) {
        y = Math.max(...occupied.filter((other) => x < other.x + other.width && x + width > other.x && y < other.y + other.height && y + height > other.y)
          .map((other) => other.y + other.height + 28));
      }
      occupied.push({ x, y, width, height });
      return y === song.canvas_position.y ? song : { ...song, canvas_position: { x, y } };
    });
    normalized = { ...normalized, songs, loose_placements: cards };
  }
  const byId = new Map(normalized.patterns.map((pattern) => [pattern.id, pattern]));
  let refreshed = false;
  const loose = (normalized.loose_placements ?? []).map((placement) => {
    const pattern = placement.clip.pattern_id == null ? undefined : byId.get(placement.clip.pattern_id);
    if (!pattern) return placement;
    const clip = placement.clip;
    const name = clip.name ?? pattern.name;
    if (clip.notes === pattern.notes && clip.audio === pattern.audio && clip.loop_unit_beats === pattern.length_beats && clip.name === name) return placement;
    refreshed = true;
    return { ...placement, clip: { ...clip, notes: pattern.notes, audio: pattern.audio, loop_unit_beats: pattern.length_beats, name } };
  });
  if (refreshed) normalized = { ...normalized, loose_placements: loose };
  return normalized;
}

function sessionFromSong(project: ProjectDocument, song: SongDocument): Session {
  const { id: _id, name: _name, canvas_position: _position, ...local } = song;
  return {
    ...local,
    title: project.title,
    author: project.author,
    notes: project.notes,
    patterns: project.patterns,
    instruments: project.instruments,
    imports: project.imports,
    graph_synths: project.graph_synths,
  };
}

export function projectSongSession(project: ProjectDocument, songId: number): Session | undefined {
  const song = project.songs.find(({ id }) => id === songId);
  return song ? refreshPlacementCaches(sessionFromSong(project, song)) : undefined;
}

export function commitSongSession(project: ProjectDocument, songId: number, session: Session): ProjectDocument {
  const index = project.songs.findIndex(({ id }) => id === songId);
  if (index < 0) return project;
  const prior = project.songs[index];
  const canonical = refreshPlacementCaches(session);
  const song = songFromSession(canonical, songId, prior.name, prior.canvas_position);
  const oldNames = new Map((project.patterns ?? []).map((pattern) => [pattern.id, pattern.name]));
  const renamed = new Map((canonical.patterns ?? []).filter((pattern) => oldNames.has(pattern.id) && oldNames.get(pattern.id) !== pattern.name)
    .map((pattern) => [pattern.id, { before: oldNames.get(pattern.id), after: pattern.name }]));
  const inheritName = <T extends { pattern_id?: number; name?: string }>(clip: T): T => {
    const change = clip.pattern_id == null ? undefined : renamed.get(clip.pattern_id);
    return change && clip.name === change.before ? { ...clip, name: change.after } : clip;
  };
  return {
    ...project,
    title: canonical.title,
    author: canonical.author,
    notes: canonical.notes,
    patterns: canonical.patterns ?? [],
    instruments: canonical.instruments ?? [],
    imports: canonical.imports ?? [],
    graph_synths: canonical.graph_synths ?? [],
    songs: project.songs.map((candidate) => {
      const selected = candidate.id === songId ? song : candidate;
      return renamed.size ? { ...selected, tracks: selected.tracks.map((track) => ({ ...track, clips: track.clips.map(inheritName) })) } : selected;
    }),
    loose_placements: renamed.size ? project.loose_placements?.map((placement) => ({ ...placement, clip: inheritName(placement.clip) })) : project.loose_placements,
  };
}

export function createSong(
  project: ProjectDocument,
  input: { name?: string; canvasPosition?: CanvasPosition } = {},
): { project: ProjectDocument; songId: number } {
  const songId = Math.max(project.next_song_id, project.songs.reduce((max, song) => Math.max(max, song.id + 1), 1));
  const song: SongDocument = {
    id: songId,
    name: input.name ?? `Song ${project.songs.length + 1}`,
    canvas_position: input.canvasPosition ?? { x: project.songs.length * 240, y: 0 },
    bpm: 120,
    time_signature: [4, 4],
    tracks: [],
  };
  return { project: { ...project, songs: [...project.songs, song], next_song_id: songId + 1 }, songId };
}

export function renameSong(project: ProjectDocument, songId: number, name: string): ProjectDocument {
  const trimmed = name.trim();
  if (!trimmed) return project;
  let changed = false;
  const songs = project.songs.map((song) => {
    if (song.id !== songId || song.name === trimmed) return song;
    changed = true;
    return { ...song, name: trimmed, preserved: song.preserved ? { ...song.preserved, song_name: trimmed } : song.preserved };
  });
  return changed ? { ...project, songs } : project;
}

export function moveSong(project: ProjectDocument, songId: number, canvasPosition: CanvasPosition): ProjectDocument {
  let changed = false;
  const songs = project.songs.map((song) => {
    if (song.id !== songId) return song;
    changed = true;
    return { ...song, canvas_position: canvasPosition };
  });
  return changed ? { ...project, songs } : project;
}

export function validateProjectDocument(project: ProjectDocument): ProjectValidationIssue[] {
  const issues: ProjectValidationIssue[] = [];
  const songIds = new Set<number>();
  const patterns = new Map<number, Pattern>(project.patterns.map((pattern) => [pattern.id, pattern]));
  const instruments = new Set(project.instruments.map(({ id }) => id));
  for (const song of project.songs) {
    if (songIds.has(song.id)) issues.push({ kind: "duplicate_song_id", songId: song.id });
    songIds.add(song.id);
    const chains = new Set((song.effect_chains ?? []).map(({ id }) => id));
    for (const track of song.tracks) {
      if (track.effect_chain_id != null && !chains.has(track.effect_chain_id)) {
        issues.push({ kind: "dangling_effect_chain", songId: song.id, trackId: track.id, effectChainId: track.effect_chain_id });
      }
      for (const clip of track.clips) {
        if (clip.pattern_id != null && !patterns.has(clip.pattern_id)) {
          issues.push({ kind: "dangling_pattern", songId: song.id, trackId: track.id, clipId: clip.id, patternId: clip.pattern_id });
        }
      }
    }
  }
  for (const pattern of project.patterns) {
    if (pattern.instrument_id != null && !instruments.has(pattern.instrument_id)) {
      issues.push({ kind: "dangling_instrument", patternId: pattern.id, instrumentId: pattern.instrument_id });
    }
  }
  for (const placement of project.loose_placements ?? []) {
    if (placement.clip.pattern_id != null && !patterns.has(placement.clip.pattern_id)) {
      issues.push({ kind: "dangling_pattern", clipId: placement.clip.id, patternId: placement.clip.pattern_id });
    }
  }
  if (project.next_song_id <= Math.max(0, ...project.songs.map(({ id }) => id))) {
    issues.push({ kind: "invalid_next_song_id" });
  }
  return issues;
}

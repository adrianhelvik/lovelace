import { newTrackName } from "./trackNames";
import type { Clip, InstrumentDefinition, LoosePlacement, Pattern, ProjectDocument, Session, Track } from "./types";
import { commitSongSession, projectSongSession, validateProjectDocument, type CanvasPosition } from "./projectDocument";
import { addLoosePhrase } from "./canvasPlacements";
import { normalizePhraseWorkspace } from "./phraseWorkspace";
import { mergeSessionDependencies } from "./songImport";
import { recordedAudioExpr } from "./recordingClip";
import { followLengthBeats } from "./clipTempo";
import { formatFollowArgs, type FollowEdit } from "./warp";

export type FileImportDestination =
  | { kind: "canvas"; position: CanvasPosition; bpm: number }
  | { kind: "song"; songId: number; offsetBars?: number; y?: number }
  | { kind: "lane"; songId: number; trackId: number; offsetBars?: number };

const nextId = (ids: readonly number[]) => Math.max(0, ...ids) + 1;

function assertDestination(destination: FileImportDestination): void {
  if (destination.kind === "canvas" && (!Number.isFinite(destination.bpm) || destination.bpm <= 0)) throw new Error("Canvas import tempo must be positive.");
  if (destination.kind !== "canvas" && (!Number.isFinite(destination.offsetBars ?? 0) || (destination.offsetBars ?? 0) < 0)) throw new Error("Import offset must be a non-negative bar position.");
  if (destination.kind === "song" && destination.y != null && (!Number.isFinite(destination.y) || destination.y < 0)) throw new Error("Import vertical position must be non-negative.");
}

function freeCanvasPosition(project: ProjectDocument): CanvasPosition {
  const bottoms = [
    ...project.patterns.map((phrase) => (phrase.canvas_position?.y ?? 0) + 154),
    ...project.songs.map((song) => song.canvas_position.y + 180),
  ];
  return { x: 52, y: Math.max(48, ...bottoms) };
}

function valid(project: ProjectDocument): ProjectDocument {
  const issues = validateProjectDocument(project);
  if (issues.length) throw new Error(`Imported file has invalid references: ${issues.map(({ kind }) => kind).join(", ")}.`);
  return project;
}

function withLegacyLoosePlacements(project: ProjectDocument): ProjectDocument {
  if (project.loose_placements != null) return project;
  const used = new Set(project.songs.flatMap(song => song.tracks.flatMap(track => track.clips.map(clip => clip.pattern_id))));
  const loose_placements: LoosePlacement[] = project.patterns.filter(pattern => !used.has(pattern.id)).map((pattern, index) => ({
    id: index + 1, canvas_position: pattern.canvas_position ?? { x: 52 + index % 4 * 236, y: 48 + Math.floor(index / 4) * 154 },
    beats_per_bar: 4,
    clip: { id: index + 1, start_bars: 0, length_bars: Math.max(.25, pattern.length_beats / 4), notes: pattern.notes,
      pattern_id: pattern.id, loop_unit_beats: pattern.length_beats, name: pattern.name, audio: pattern.audio },
  }));
  return { ...project, loose_placements };
}

function remapAssets(project: ProjectDocument, imported: Session, position?: CanvasPosition) {
  const authoredPhrases = new Set((imported.patterns ?? []).map(({ id }) => id));
  const authoredSounds = new Set((imported.instruments ?? []).map(({ id }) => id));
  const authoredTracks = new Set<number>();
  for (const track of imported.tracks) {
    if (authoredTracks.has(track.id)) throw new Error(`Duplicate imported track ID ${track.id}.`);
    authoredTracks.add(track.id);
  }
  for (const track of imported.tracks) {
    if (track.group_id != null && !authoredTracks.has(track.group_id)) throw new Error(`Imported track ${track.id} references missing group ${track.group_id}.`);
  }
  for (const track of imported.tracks) for (const clip of track.clips) {
    if (clip.pattern_id != null && !authoredPhrases.has(clip.pattern_id)) throw new Error(`Imported clip ${clip.id} references missing phrase ${clip.pattern_id}.`);
  }
  for (const phrase of imported.patterns ?? []) {
    if (phrase.instrument_id != null && !authoredSounds.has(phrase.instrument_id)) throw new Error(`Imported phrase ${phrase.id} references missing instrument ${phrase.instrument_id}.`);
  }
  const session = normalizePhraseWorkspace(imported);
  let instrumentId = nextId(project.instruments.map(({ id }) => id));
  let phraseId = nextId(project.patterns.map(({ id }) => id));
  const instruments = new Map<number, number>();
  const newInstruments: InstrumentDefinition[] = (session.instruments ?? []).map((sound) => {
    if (instruments.has(sound.id)) throw new Error(`Duplicate imported instrument ID ${sound.id}.`);
    const id = instrumentId++;
    instruments.set(sound.id, id);
    return { ...structuredClone(sound), id };
  });
  const phrases = new Map<number, number>();
  const authored = session.patterns ?? [];
  const originX = authored.length ? Math.min(...authored.map((phrase) => phrase.canvas_position?.x ?? 0)) : 0;
  const originY = authored.length ? Math.min(...authored.map((phrase) => phrase.canvas_position?.y ?? 0)) : 0;
  const newPatterns: Pattern[] = authored.map((phrase, index) => {
    if (phrases.has(phrase.id)) throw new Error(`Duplicate imported phrase ID ${phrase.id}.`);
    const id = phraseId++;
    phrases.set(phrase.id, id);
    const sourcePosition = phrase.canvas_position ?? { x: (index % 4) * 236, y: Math.floor(index / 4) * 154 };
    return {
      ...structuredClone(phrase), id,
      instrument_id: phrase.instrument_id == null ? undefined : instruments.get(phrase.instrument_id),
      canvas_position: position ? { x: position.x + sourcePosition.x - originX, y: position.y + sourcePosition.y - originY } : sourcePosition,
    };
  });
  const dependencies = mergeSessionDependencies(project, session);
  return { session, instruments: newInstruments, patterns: newPatterns, instrumentIds: instruments, phraseIds: phrases, dependencies };
}

/** Import a parsed MIDI/session into an explicit canvas, song, or lane scope. */
export function importParsedSession(project: ProjectDocument, imported: Session, destination: FileImportDestination): ProjectDocument {
  assertDestination(destination);
  const base = destination.kind === "canvas" ? withLegacyLoosePlacements(project) : project;
  const mapped = remapAssets(base, imported, destination.kind === "canvas" ? destination.position : undefined);
  let result: ProjectDocument = {
    ...base,
    instruments: [...base.instruments, ...mapped.instruments],
    patterns: [...base.patterns, ...mapped.patterns],
    ...mapped.dependencies,
  };
  if (destination.kind === "canvas") {
    const beatsPerBar = Math.max(1, mapped.session.time_signature[0]);
    const represented = new Set<number>();
    const occurrences: LoosePlacement[] = [...(result.loose_placements ?? [])];
    let id = nextId(occurrences.map((placement) => placement.id));
    for (const track of mapped.session.tracks.filter((item) => !item.is_group)) {
      for (const clip of track.clips) {
        const phraseId = clip.pattern_id == null ? undefined : mapped.phraseIds.get(clip.pattern_id);
        const phrase = mapped.patterns.find((item) => item.id === phraseId);
        if (phraseId == null || !phrase) continue;
        represented.add(phraseId);
        occurrences.push({ id, beats_per_bar: beatsPerBar,
          canvas_position: { x: (phrase.canvas_position?.x ?? destination.position.x) + clip.start_bars * 48,
            y: phrase.canvas_position?.y ?? destination.position.y },
          clip: { ...structuredClone(clip), id: id++, start_bars: 0, pattern_id: phraseId,
            notes: phrase.notes, audio: phrase.audio, loop_unit_beats: phrase.length_beats },
        });
      }
    }
    result = { ...result, loose_placements: occurrences };
    for (const phrase of mapped.patterns.filter((item) => !represented.has(item.id))) {
      result = addLoosePhrase(result, phrase.id, phrase.canvas_position ?? destination.position);
    }
    return valid(result);
  }
  const target = projectSongSession(result, destination.songId);
  if (!target) throw new Error(`Song ${destination.songId} no longer exists.`);
  let trackId = nextId(target.tracks.map(({ id }) => id));
  let clipId = nextId(target.tracks.flatMap((track) => track.clips.map(({ id }) => id)));
  const offset = destination.offsetBars ?? 0;
  // A bar count is local to its time signature. Scale spans so imported
  // musical beats survive when a 3/4 file joins a 4/4 destination grid.
  const barScale = Math.max(1, mapped.session.time_signature[0]) / Math.max(1, target.time_signature[0]);
  const trackIds = new Map<number, number>();
  const sourceClipYs = destination.kind === "song" && destination.y != null
    ? mapped.session.tracks.filter((track) => !track.is_group).flatMap((track, index) =>
      track.clips.map((clip) => clip.canvas_y ?? index * 64)) : [];
  const sourceTop = sourceClipYs.length ? Math.min(...sourceClipYs) : 0;
  const importedTracks = mapped.session.tracks.map((track, trackIndex) => {
    const visualTrackIndex = mapped.session.tracks.slice(0, trackIndex).filter((item) => !item.is_group).length;
    const id = trackId++;
    trackIds.set(track.id, id);
    return { ...structuredClone(track), id, clips: track.clips.map((clip) => ({
      ...structuredClone(clip), id: clipId++, start_bars: clip.start_bars * barScale + offset,
      length_bars: clip.length_bars * barScale,
      ...(destination.kind === "song" && destination.y != null && !track.is_group
        ? { canvas_y: destination.y + (clip.canvas_y ?? visualTrackIndex * 64) - sourceTop } : {}),
      pattern_id: clip.pattern_id == null ? undefined : mapped.phraseIds.get(clip.pattern_id),
    })) };
  }).map((track) => ({ ...track, group_id: track.group_id == null ? undefined : trackIds.get(track.group_id) }));
  if (destination.kind === "song") {
    result = commitSongSession(result, destination.songId, { ...target, tracks: [...target.tracks, ...importedTracks] });
  } else {
    const lane = target.tracks.find(({ id }) => id === destination.trackId);
    if (!lane) throw new Error(`Track ${destination.trackId} no longer exists.`);
    if (lane.locked || lane.is_group) throw new Error(`Track ${destination.trackId} cannot accept an import.`);
    const clips = importedTracks.filter((track) => !track.is_group).flatMap((track) => track.clips);
    result = commitSongSession(result, destination.songId, { ...target, tracks: target.tracks.map((track) =>
      track.id === destination.trackId ? { ...track, clips: [...track.clips, ...clips] } : track) });
  }
  return valid(result);
}

/** Create a true audio phrase from the length of an audio file. Canvas scope also creates an occurrence.
 *  With `follow` set, the audio follows the song's tempo and lasts the beats it
 *  holds at its own tempo. */
export function importAudio(project: ProjectDocument, path: string, durationSeconds: number, destination: FileImportDestination, follow?: FollowEdit | null): ProjectDocument {
  assertDestination(destination);
  if (!Number.isFinite(durationSeconds) || !(durationSeconds > 0)) throw new Error("The audio file has no length.");
  const base = destination.kind === "canvas" ? withLegacyLoosePlacements(project) : project;
  const song = destination.kind === "canvas" ? undefined : base.songs.find(({ id }) => id === destination.songId);
  if (destination.kind !== "canvas" && !song) throw new Error(`Song ${destination.songId} no longer exists.`);
  const bpm = destination.kind === "canvas" ? destination.bpm : song!.bpm;
  const lengthBeats = Math.max(0.25, follow ? followLengthBeats(follow, durationSeconds) : durationSeconds * bpm / 60);
  const id = nextId(base.patterns.map(({ id }) => id));
  const name = path.slice(Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\")) + 1).replace(/\.[^.]+$/, "") || `Audio ${id}`;
  const audio = follow ? `warp(${recordedAudioExpr(path)}, ${formatFollowArgs(follow)})` : recordedAudioExpr(path);
  const phrase: Pattern = { id, name, notes: [], audio, length_beats: lengthBeats,
    canvas_position: destination.kind === "canvas" ? destination.position : freeCanvasPosition(base) };
  const result = { ...base, patterns: [...base.patterns, phrase] };
  if (destination.kind === "canvas") return valid(addLoosePhrase(result, id, destination.position));
  const target = projectSongSession(result, destination.songId)!;
  const bars = lengthBeats / Math.max(1, target.time_signature[0]);
  const nextClipId = nextId(target.tracks.flatMap((track) => track.clips.map(({ id }) => id)));
  const clip: Clip = { id: nextClipId, start_bars: destination.offsetBars ?? 0, length_bars: bars, notes: [], audio: phrase.audio, pattern_id: id, loop_unit_beats: lengthBeats, name,
    ...(destination.kind === "song" && destination.y != null ? { canvas_y: destination.y } : {}) };
  if (destination.kind === "lane") {
    const lane = target.tracks.find(({ id }) => id === destination.trackId);
    if (!lane) throw new Error(`Track ${destination.trackId} no longer exists.`);
    if (lane.locked || lane.is_group) throw new Error(`Track ${destination.trackId} cannot accept an import.`);
    return valid(commitSongSession(result, destination.songId, { ...target, tracks: target.tracks.map((track) => track.id === lane.id ? { ...track, clips: [...track.clips, clip] } : track) }));
  }
  const newTrack: Track = { id: nextId(target.tracks.map(({ id }) => id)), name: newTrackName(target.tracks, name), instrument: "sine(440)", clips: [clip] };
  return valid(commitSongSession(result, destination.songId, { ...target, tracks: [...target.tracks, newTrack] }));
}

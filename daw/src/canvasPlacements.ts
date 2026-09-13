import type { Clip, LoosePlacement, Pattern, ProjectDocument, SongDocument, Track } from "./types";
import { normalizeProjectDocument } from "./projectDocument";

export type PlacementSource = { kind: "loose"; id: number } | { kind: "song"; songId: number; trackId: number; clipId: number };
export type PlacementTarget = { kind: "loose"; position: { x: number; y: number } } | { kind: "song"; songId: number; startBeats: number; y: number };
export type PlacementSelection = PlacementSource;
export interface TransferInput { source: PlacementSource; target: PlacementTarget; mode: "move" | "copy" | "repeat" }
export interface TransferResult { project: ProjectDocument; selection?: PlacementSelection; error?: string }

const beatsPerBar = (song: SongDocument): number => song.time_signature[0];
const nextId = (ids: number[]): number => Math.max(0, ...ids) + 1;
const copyPattern = (pattern: Pattern, id: number): Pattern => ({ ...structuredClone(pattern), id, source_name: undefined, name: `${pattern.name ?? "Phrase"} copy` });
const cloneClip = (clip: Clip): Clip => structuredClone(clip);

/** Create an explicit free occurrence for a newly authored phrase. */
export function addLoosePhrase(project: ProjectDocument, phraseId: number, position: { x: number; y: number }): ProjectDocument {
  const pattern = project.patterns.find(({ id }) => id === phraseId);
  if (!pattern) return project;
  const loose = project.loose_placements ?? [];
  const id = nextId(loose.map((placement) => placement.id));
  return { ...project, loose_placements: [...loose, {
    id, canvas_position: position, beats_per_bar: 4,
    clip: { id, start_bars: 0, length_bars: Math.max(0.25, pattern.length_beats / 4), notes: pattern.notes,
      pattern_id: phraseId, loop_unit_beats: pattern.length_beats, name: pattern.name, audio: pattern.audio },
  }] };
}

/** Atomic occurrence transfer. A repeated occurrence shares its phrase; a copied one owns a new phrase. */
export function transferPlacement(inputProject: ProjectDocument, input: TransferInput): TransferResult {
  const project = normalizeProjectDocument(inputProject);
  const fail = (error: string): TransferResult => ({ project: inputProject, error });
  const loose = project.loose_placements ?? [];
  const source = input.source;
  const target = input.target;
  const sourceLoose = source.kind === "loose" ? loose.find(({ id }) => id === source.id) : undefined;
  const sourceSong = source.kind === "song" ? project.songs.find(({ id }) => id === source.songId) : undefined;
  const sourceTrack = source.kind === "song" ? sourceSong?.tracks.find(({ id }) => id === source.trackId)
    : project.songs.find(({ id }) => id === sourceLoose?.source_song_id)?.tracks.find(({ id }) => id === sourceLoose?.source_track_id);
  const sourceClip = source.kind === "song" ? sourceTrack?.clips.find(({ id }) => id === source.clipId) : sourceLoose?.clip;
  if (!sourceClip) return fail("Source occurrence was not found");
  if (sourceClip.locked || sourceTrack?.locked) return fail("Source occurrence is locked");
  const targetSong = target.kind === "song" ? project.songs.find(({ id }) => id === target.songId) : undefined;
  if (input.target.kind === "song" && !targetSong) return fail("Destination song was not found");
  if (input.target.kind === "song" && (!Number.isFinite(input.target.startBeats) || input.target.startBeats < 0 || !Number.isFinite(input.target.y))) return fail("Invalid destination position");
  if (input.target.kind === "loose" && (!Number.isFinite(input.target.position.x) || !Number.isFinite(input.target.position.y))) return fail("Invalid destination position");
  const originSong = sourceSong ?? project.songs.find(({ id }) => id === sourceLoose?.source_song_id);
  const crossSong = targetSong && originSong?.id !== targetSong.id;
  if (crossSong && sourceTrack && (sourceTrack.group_id != null || sourceTrack.sends?.length || sourceTrack.effect_chain_id != null ||
    originSong?.buses?.length || originSong?.ducks?.length || originSong?.master_mix?.length)) {
    return fail("Cross-song routing for grouped, sent, or shared-effect tracks requires an explicit destination track");
  }
  if (targetSong && sourceLoose?.source_track_id != null && !sourceTrack) return fail("Original routing track was not found");
  const originalMeter = sourceSong ? beatsPerBar(sourceSong) : sourceLoose!.beats_per_bar;
  const targetMeter = targetSong ? beatsPerBar(targetSong) : originalMeter;
  if (!Number.isFinite(originalMeter) || originalMeter <= 0 || !Number.isFinite(targetMeter) || targetMeter <= 0) return fail("Invalid song meter");
  let patterns = project.patterns;
  let clip = cloneClip(sourceClip);
  if (input.mode === "copy" && clip.pattern_id != null) {
    const sourcePattern = patterns.find(({ id }) => id === clip.pattern_id);
    if (!sourcePattern) return fail("Source phrase was not found");
    const id = nextId(patterns.map((pattern) => pattern.id));
    patterns = [...patterns, copyPattern(sourcePattern, id)];
    clip = { ...clip, pattern_id: id, notes: patterns[patterns.length - 1].notes };
  }
  clip.length_bars = sourceClip.length_bars * originalMeter / targetMeter;
  let songs = project.songs;
  let placements = loose;
  if (input.mode === "move") {
    if (source.kind === "loose") placements = placements.filter(({ id }) => id !== source.id);
    else songs = songs.map((song) => song.id !== sourceSong!.id ? song : ({ ...song, tracks: song.tracks.map((track) => track.id !== sourceTrack!.id ? track :
      ({ ...track, clips: track.clips.filter(({ id }) => id !== sourceClip.id) })) }));
  }
  if (input.target.kind === "loose") {
    const id = input.mode === "move" && sourceLoose ? sourceLoose.id : nextId(placements.map(({ id }) => id));
    const occurrence: LoosePlacement = { id, clip: { ...clip, start_bars: 0 }, canvas_position: input.target.position,
      beats_per_bar: originalMeter, source_song_id: sourceSong?.id ?? sourceLoose?.source_song_id,
      source_track_id: sourceTrack?.id ?? sourceLoose?.source_track_id };
    return { project: { ...project, patterns, songs, loose_placements: [...placements, occurrence] }, selection: { kind: "loose", id } };
  }
  const destSong = targetSong!;
  let destTrack: Track | undefined = sourceSong?.id === destSong.id ? sourceTrack : undefined;
  if (!destTrack && sourceLoose?.source_song_id === destSong.id) destTrack = destSong.tracks.find(({ id }) => id === sourceLoose.source_track_id);
  let newTrack: Track | undefined;
  if (!destTrack) {
    if (sourceTrack) {
      newTrack = { ...sourceTrack, id: nextId(destSong.tracks.map(({ id }) => id)), name: sourceTrack.name, clips: [],
        effects: sourceTrack.effects?.map((effect) => ({ ...effect })) };
    } else {
      const pattern = patterns.find(({ id }) => id === clip.pattern_id);
      newTrack = { id: nextId(destSong.tracks.map(({ id }) => id)), name: clip.name ?? pattern?.name ?? "Region",
        instrument: "sine(440)", clips: [] };
    }
    destTrack = newTrack;
  }
  if (destTrack.locked) return fail("Destination track is locked");
  const id = nextId(destSong.tracks.flatMap((track) => track.clips.map((item) => item.id)));
  clip = { ...clip, id, start_bars: input.target.startBeats / targetMeter, canvas_y: input.target.y };
  songs = songs.map((song) => song.id !== destSong.id ? song : ({ ...song, tracks: newTrack
    ? [...song.tracks, { ...newTrack, clips: [clip] }]
    : song.tracks.map((track) => track.id === destTrack!.id ? { ...track, clips: [...track.clips, clip] } : track) }));
  return { project: { ...project, patterns, songs, loose_placements: placements }, selection: { kind: "song", songId: destSong.id, trackId: destTrack.id, clipId: id } };
}

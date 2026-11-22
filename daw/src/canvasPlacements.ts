import { newTrackName, soundName } from "./trackNames";
import type { Clip, LoosePlacement, Pattern, ProjectDocument, SongDocument, Track } from "./types";
import { copiedClipName, normalizeProjectDocument } from "./projectDocument";

export type PlacementSource = { kind: "loose"; id: number } | { kind: "song"; songId: number; trackId: number; clipId: number };
export type PlacementTarget = { kind: "loose"; position: { x: number; y: number } } | { kind: "song"; songId: number; startBeats: number; y: number };
export type PlacementSelection = PlacementSource;
export interface TransferInput { source: PlacementSource; target: PlacementTarget; mode: "move" | "copy" | "repeat" }
export interface TransferResult { project: ProjectDocument; selection?: PlacementSelection; error?: string }

export function samePlacement(a: PlacementSource | null | undefined, b: PlacementSource): boolean {
  if (!a) return false;
  if (a.kind === "loose") return b.kind === "loose" && a.id === b.id;
  return b.kind === "song" && a.songId === b.songId && a.trackId === b.trackId && a.clipId === b.clipId;
}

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
  if (!sourceClip) return fail("This phrase no longer exists");
  if (sourceClip.locked || sourceTrack?.locked) return fail("This clip or its track is locked");
  const targetSong = target.kind === "song" ? project.songs.find(({ id }) => id === target.songId) : undefined;
  if (input.target.kind === "song" && !targetSong) return fail("Destination song was not found");
  if (input.target.kind === "song" && (!Number.isFinite(input.target.startBeats) || input.target.startBeats < 0 || !Number.isFinite(input.target.y))) return fail("Invalid destination position");
  if (input.target.kind === "loose" && (!Number.isFinite(input.target.position.x) || !Number.isFinite(input.target.position.y))) return fail("Invalid destination position");
  const originSong = sourceSong ?? project.songs.find(({ id }) => id === sourceLoose?.source_song_id);
  const crossSong = targetSong && originSong?.id !== targetSong.id;
  const sourceGroup = originSong?.tracks.find(({ id }) => id === sourceTrack?.group_id);
  const sourceBuses = originSong?.buses?.filter((bus) => sourceTrack &&
    (bus.inputs?.includes(sourceTrack.id) || sourceTrack.sends?.some((send) => send.bus === bus.name))) ?? [];
  if (crossSong && sourceGroup && originSong?.buses?.some((bus) => bus.inputs?.includes(sourceGroup.id))) {
    return fail("Group bus routing needs an explicit destination");
  }
  if (crossSong && sourceBuses.some((bus) => bus.source && !bus.modified)) return fail("Verbatim bus routing needs an explicit destination");
  if (crossSong && sourceTrack?.sends?.some((send) => send.source && !send.modified)) return fail("Verbatim send routing needs an explicit destination");
  if (crossSong && sourceBuses.some((bus) => bus.inputs?.some((id) => id !== sourceTrack?.id))) {
    return fail("Shared bus inputs need an explicit destination");
  }
  if (crossSong && sourceTrack?.sends?.some((send) => !sourceBuses.some((bus) => bus.name === send.bus))) return fail("Source send bus was not found");
  const affectedNames = new Set([sourceTrack?.name, ...sourceBuses.map((bus) => bus.name)]);
  if (crossSong && originSong?.ducks?.some((duck) => affectedNames.has(duck.trigger) || affectedNames.has(duck.target))) {
    return fail("Cross-song duck routing needs an explicit destination");
  }
  if (crossSong && sourceTrack?.effect_chain_id != null && !originSong?.effect_chains?.some(({ id }) => id === sourceTrack.effect_chain_id)) {
    return fail("Source effect chain was not found");
  }
  if (crossSong && sourceTrack?.group_id != null && !sourceGroup) return fail("Source group was not found");
  if (crossSong && sourceGroup && (sourceGroup.sends?.length || sourceGroup.effect_chain_id != null || sourceGroup.group_id != null)) {
    return fail("Nested or routed group needs an explicit destination");
  }
  if (crossSong && sourceTrack && originSong?.sections?.some((section) => section.track_overrides?.[String(sourceTrack.id)])) {
    return fail("Section-specific track routing needs an explicit destination");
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
    const copy = copyPattern(sourcePattern, id);
    patterns = [...patterns, copy];
    clip = { ...clip, pattern_id: id, notes: copy.notes, name: copiedClipName(clip.name, sourcePattern.name, copy.name) };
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
  let newGroup: Track | undefined;
  let clonedBuses = destSong.buses ?? [];
  let clonedMix = destSong.master_mix ?? [];
  if (!destTrack) {
    if (sourceTrack) {
      const names = new Map<string, string>();
      if (crossSong) {
        for (const bus of sourceBuses) {
          let name = bus.name;
          for (let suffix = 2; clonedBuses.some((item) => item.name === name); suffix++) name = `${bus.name} ${suffix}`;
          names.set(bus.name, name);
          clonedBuses = [...clonedBuses, { ...structuredClone(bus), id: nextId(clonedBuses.map(({ id }) => id)), name,
            inputs: bus.inputs?.includes(sourceTrack.id) ? [nextId(destSong.tracks.map(({ id }) => id)) + (sourceGroup ? 1 : 0)] : [], source: undefined, modified: true }];
          clonedMix = [...clonedMix, ...(originSong?.master_mix ?? []).filter((entry) => entry.bus === bus.name)
            .map((entry) => ({ ...entry, bus: name }))];
        }
      }
      const chain = originSong?.effect_chains?.find(({ id }) => id === sourceTrack.effect_chain_id);
      if (crossSong && sourceGroup) newGroup = { ...structuredClone(sourceGroup), id: nextId(destSong.tracks.map(({ id }) => id)), clips: [] };
      const trackId = newGroup ? newGroup.id + 1 : nextId(destSong.tracks.map(({ id }) => id));
      newTrack = { ...sourceTrack, id: nextId(destSong.tracks.map(({ id }) => id)), name: sourceTrack.name, clips: [],
        ...(newGroup ? { id: trackId, group_id: newGroup.id } : {}),
        effect_chain_id: crossSong ? undefined : sourceTrack.effect_chain_id,
        effects: structuredClone(crossSong && chain ? chain.effects : sourceTrack.effects ?? []),
        sends: crossSong ? sourceTrack.sends?.map((send) => ({ ...send, bus: names.get(send.bus) ?? send.bus, source: undefined, modified: true })) : sourceTrack.sends };
    } else {
      const pattern = patterns.find(({ id }) => id === clip.pattern_id);
      const sound = pattern?.audio ? soundName(pattern.audio)
        : project.instruments?.find(({ id }) => id === pattern?.instrument_id)?.name ?? soundName("sine(440)");
      newTrack = { id: nextId(destSong.tracks.map(({ id }) => id)), name: newTrackName(destSong.tracks, sound),
        instrument: "sine(440)", clips: [] };
    }
    destTrack = newTrack;
  }
  if (destTrack.locked) return fail("Destination track is locked");
  const id = nextId(destSong.tracks.flatMap((track) => track.clips.map((item) => item.id)));
  clip = { ...clip, id, start_bars: input.target.startBeats / targetMeter, canvas_y: input.target.y };
  songs = songs.map((song) => song.id !== destSong.id ? song : ({ ...song, buses: clonedBuses, master_mix: clonedMix, tracks: newTrack
    ? [...song.tracks, ...(newGroup ? [newGroup] : []), { ...newTrack, clips: [clip] }]
    : song.tracks.map((track) => track.id === destTrack!.id ? { ...track, clips: [...track.clips, clip] } : track) }));
  return { project: { ...project, patterns, songs, loose_placements: placements }, selection: { kind: "song", songId: destSong.id, trackId: destTrack.id, clipId: id } };
}

/** One clip in a song, as the song card on the canvas shows it. */
export interface SongClipRef { songId: number; trackId: number; clipId: number }

function editSongClip(project: ProjectDocument, ref: SongClipRef, edit: (clips: Clip[], clip: Clip) => Clip[]): ProjectDocument {
  const song = project.songs.find(({ id }) => id === ref.songId);
  const track = song?.tracks.find(({ id }) => id === ref.trackId);
  const clip = track?.clips.find(({ id }) => id === ref.clipId);
  if (!song || !track || !clip || clip.locked || track.locked) return project;
  return { ...project, songs: project.songs.map((item) => item !== song ? item : ({ ...item,
    tracks: item.tracks.map((row) => row !== track ? row : ({ ...row, clips: edit(row.clips, clip) })) })) };
}

/** Mute or unmute one clip in a song. A locked clip stays as it is. */
export function setPlacementMuted(project: ProjectDocument, ref: SongClipRef, muted: boolean): ProjectDocument {
  return editSongClip(project, ref, (clips, clip) => clips.map((item) => item === clip ? { ...item, muted } : item));
}

/** Take one clip out of a song. Its phrase stays in the project. */
export function removePlacement(project: ProjectDocument, ref: SongClipRef): ProjectDocument {
  return editSongClip(project, ref, (clips, clip) => clips.filter((item) => item !== clip));
}

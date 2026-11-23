import { describe, expect, it } from "vitest";
import { addLoosePhrase, removePlacement, setPlacementMuted, transferPlacement } from "./canvasPlacements";
import { createSong, normalizeProjectDocument } from "./projectDocument";
import type { ProjectDocument } from "./types";

const base = (): ProjectDocument => ({ schema_version: 2, next_song_id: 2, songs: [{ id: 1, name: "First", canvas_position: { x: 0, y: 0 }, bpm: 120,
  time_signature: [4, 4], tracks: [{ id: 7, name: "Keys", instrument: "sine(@pitch)", clips: [{ id: 1, start_bars: 2,
    length_bars: 2, pattern_id: 10, notes: [], transpose: 5, gain: 0.5, loop: true, fade_out_beats: 1 }] }] }],
  patterns: [{ id: 10, name: "Phrase", notes: [], length_beats: 8 }, { id: 11, name: "Unplaced", notes: [], length_beats: 3 }],
  instruments: [], imports: [], graph_synths: [] });

describe("canvas occurrence transactions", () => {
  it("materializes only unplaced legacy patterns once, respecting intentionally empty lists", () => {
    const normalized = normalizeProjectDocument(base());
    expect(normalized.loose_placements?.map((placement) => placement.clip.pattern_id)).toEqual([11]);
    expect(normalizeProjectDocument({ ...base(), loose_placements: [] }).loose_placements).toEqual([]);
    expect(normalizeProjectDocument(normalized).loose_placements).toEqual(normalized.loose_placements);
  });

  it("moves one song occurrence into the free canvas and back without losing transforms or track routing", () => {
    const project = normalizeProjectDocument(base());
    const free = transferPlacement(project, { source: { kind: "song", songId: 1, trackId: 7, clipId: 1 },
      target: { kind: "loose", position: { x: 100, y: 20 } }, mode: "move" });
    expect(free.error).toBeUndefined();
    expect(free.project.songs[0]?.tracks[0]?.clips).toEqual([]);
    const placement = free.project.loose_placements!.find(({ clip }) => clip.pattern_id === 10)!;
    expect(placement.clip).toMatchObject({ transpose: 5, gain: 0.5, loop: true, fade_out_beats: 1 });
    const returned = transferPlacement(free.project, { source: { kind: "loose", id: placement.id },
      target: { kind: "song", songId: 1, startBeats: 12, y: 80 }, mode: "move" });
    expect(returned.selection).toMatchObject({ kind: "song", trackId: 7 });
    expect(returned.project.songs[0]?.tracks[0]?.clips[0]).toMatchObject({ start_bars: 3, length_bars: 2, canvas_y: 80, transpose: 5 });
  });

  it("copies independent content while repeats share content and durations survive meter changes", () => {
    const original = createSong(normalizeProjectDocument(base()), { name: "Second" }).project;
    original.songs[1]!.time_signature = [3, 4];
    const copied = transferPlacement(original, { source: { kind: "song", songId: 1, trackId: 7, clipId: 1 },
      target: { kind: "song", songId: 2, startBeats: 3, y: 44 }, mode: "copy" });
    expect(copied.project.patterns).toHaveLength(3);
    expect(copied.project.songs[1]?.tracks[0]?.clips[0]).toMatchObject({ length_bars: 8 / 3, start_bars: 1, canvas_y: 44 });
    expect(copied.project.songs[1]!.tracks[0]!.clips[0]!.pattern_id).not.toBe(10);
    const repeat = transferPlacement(original, { source: { kind: "song", songId: 1, trackId: 7, clipId: 1 },
      target: { kind: "song", songId: 1, startBeats: 16, y: 10 }, mode: "repeat" });
    expect(repeat.project.patterns).toHaveLength(2);
    expect(repeat.project.songs[0]?.tracks[0]?.clips.map(({ pattern_id }) => pattern_id)).toEqual([10, 10]);
    expect(addLoosePhrase(original, 10, { x: 8, y: 9 }).loose_placements).toHaveLength(2);
  });

  it("labels a copied clip with its new phrase's name, and keeps a name the clip was given", () => {
    const named = (clipName: string) => {
      const project = normalizeProjectDocument(base());
      project.songs[0]!.tracks[0]!.clips[0]!.name = clipName;
      const copied = transferPlacement(project, { source: { kind: "song", songId: 1, trackId: 7, clipId: 1 },
        target: { kind: "song", songId: 1, startBeats: 16, y: 10 }, mode: "copy" });
      return copied.project.songs[0]!.tracks[0]!.clips[1]!.name;
    };
    expect(named("Phrase")).toBe("Phrase copy");
    expect(named("Chorus hook")).toBe("Chorus hook");
  });

  it("preserves audio fades and rejects locked or unresolved routing without changing the input", () => {
    const project = createSong(normalizeProjectDocument(base())).project;
    project.songs[1]!.time_signature = [3, 4];
    const audio = { ...project, songs: project.songs.map((song, index) => index ? song : ({ ...song, tracks: song.tracks.map((track) => ({
      ...track, clips: track.clips.map((clip) => ({ ...clip, pattern_id: undefined, audio: "file(\"take.wav\")", fade_in_beats: 2, fade_out_beats: 1 })) })) })) };
    const moved = transferPlacement(audio, { source: { kind: "song", songId: 1, trackId: 7, clipId: 1 },
      target: { kind: "song", songId: 2, startBeats: 6, y: 30 }, mode: "move" });
    expect(moved.project.songs[1]?.tracks[0]?.clips[0]).toMatchObject({ audio: "file(\"take.wav\")", length_bars: 8 / 3,
      fade_in_beats: 2, fade_out_beats: 1 });
    const locked = { ...audio, songs: audio.songs.map((song, index) => index ? song : ({ ...song, tracks: song.tracks.map((track) => ({ ...track, locked: true })) })) };
    const input = { source: { kind: "song" as const, songId: 1, trackId: 7, clipId: 1 },
      target: { kind: "loose" as const, position: { x: 3, y: 4 } }, mode: "move" as const };
    const denied = transferPlacement(locked, input);
    expect(denied.project).toBe(locked);
    expect(denied.error).toMatch(/locked/);
    const routed: ProjectDocument = { ...audio, songs: audio.songs.map((song, index) => index ? song : ({ ...song,
      buses: [{ id: 8, name: "Aux", inputs: [7], effects: [{ kind: "reverb", params: [] }] }],
      master_mix: [{ bus: "Aux", gain_db: -3 }],
      tracks: song.tracks.map((track) => ({ ...track, sends: [{ bus: "Aux", gain_db: -5 }] })) })) };
    const routedMove = transferPlacement(routed, { ...input, target: { kind: "song", songId: 2, startBeats: 0, y: 3 } });
    expect(routedMove.error).toBeUndefined();
    expect(routedMove.project.songs[1]?.buses?.[0]).toMatchObject({ name: "Aux", inputs: [1] });
    expect(routedMove.project.songs[1]?.tracks[0]?.sends?.[0]?.bus).toBe("Aux");
    expect(routedMove.project.songs[1]?.master_mix?.[0]?.gain_db).toBe(-3);
    const ducked: ProjectDocument = { ...routed, songs: routed.songs.map((song, index) => index ? song : ({ ...song,
      ducks: [{ trigger: "Aux", target: "Keys", amount_db: -3 }] })) };
    const blocked = transferPlacement(ducked, { ...input, target: { kind: "song", songId: 2, startBeats: 0, y: 3 } });
    expect(blocked.project).toBe(ducked);
    expect(blocked.error).toMatch(/duck routing/);
    const loose = transferPlacement(audio, input);
    const missing = { ...loose.project, songs: loose.project.songs.map((song, index) => index ? song : ({ ...song, tracks: [] })) };
    const unresolved = transferPlacement(missing, { source: loose.selection!, target: { kind: "song", songId: 2, startBeats: 0, y: 3 }, mode: "move" });
    expect(unresolved.project).toBe(missing);
    expect(unresolved.error).toMatch(/routing track/);
  });

  it("copies nested note gestures independently and carries group and shared FX across songs", () => {
    const project = createSong(normalizeProjectDocument(base())).project;
    project.patterns[0]!.notes = [{ pitch: 60, start_beats: 0, length_beats: 2, velocity: 1,
      expression: { bend: { from: 0, to: 2, curve: "linear", points: [{ position: 0, value: 0 }] } } }];
    project.songs[0]!.effect_chains = [{ id: 9, effects: [{ kind: "reverb", params: [] }] }];
    project.songs[0]!.tracks[0]!.effect_chain_id = 9;
    project.songs[0]!.tracks[0]!.group_id = 12;
    project.songs[0]!.tracks.push({ id: 12, name: "Folder", instrument: "", is_group: true, clips: [], volume: 0.5 });
    const result = transferPlacement(project, { source: { kind: "song", songId: 1, trackId: 7, clipId: 1 },
      target: { kind: "song", songId: 2, startBeats: 0, y: 30 }, mode: "copy" });
    expect(result.error).toBeUndefined();
    const group = result.project.songs[1]!.tracks[0]!;
    const track = result.project.songs[1]!.tracks[1]!;
    expect(group).toMatchObject({ is_group: true, volume: 0.5, clips: [] });
    expect(track).toMatchObject({ group_id: group.id, effect_chain_id: undefined, effects: [{ kind: "reverb", params: [] }] });
    const copiedId = track.clips[0]!.pattern_id!;
    result.project.patterns.find(({ id }) => id === copiedId)!.notes[0]!.expression!.bend!.points![0]!.value = 5;
    expect(project.patterns[0]!.notes[0]!.expression!.bend!.points![0]!.value).toBe(0);
  });

  it("mutes, unmutes and removes one clip in a song without touching its phrase", () => {
    const project = normalizeProjectDocument(base());
    const source = { songId: 1, trackId: 7, clipId: 1 };
    const muted = setPlacementMuted(project, source, true);
    expect(muted.songs[0]?.tracks[0]?.clips[0]?.muted).toBe(true);
    expect(setPlacementMuted(muted, source, false).songs[0]!.tracks[0]!.clips[0]!.muted).toBe(false);
    const removed = removePlacement(project, source);
    expect(removed.songs[0]?.tracks[0]?.clips).toEqual([]);
    expect(removed.patterns.map(({ id }) => id)).toEqual(project.patterns.map(({ id }) => id));
  });

  it("leaves a locked clip as it is", () => {
    const project = normalizeProjectDocument(base());
    project.songs[0]!.tracks[0]!.clips[0]!.locked = true;
    const source = { songId: 1, trackId: 7, clipId: 1 };
    expect(removePlacement(project, source)).toBe(project);
    expect(setPlacementMuted(project, source, true)).toBe(project);
  });
});


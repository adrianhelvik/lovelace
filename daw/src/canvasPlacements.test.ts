import { describe, expect, it } from "vitest";
import { addLoosePhrase, transferPlacement } from "./canvasPlacements";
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
    expect(free.project.songs[0].tracks[0].clips).toEqual([]);
    const placement = free.project.loose_placements!.find(({ clip }) => clip.pattern_id === 10)!;
    expect(placement.clip).toMatchObject({ transpose: 5, gain: 0.5, loop: true, fade_out_beats: 1 });
    const returned = transferPlacement(free.project, { source: { kind: "loose", id: placement.id },
      target: { kind: "song", songId: 1, startBeats: 12, y: 80 }, mode: "move" });
    expect(returned.selection).toMatchObject({ kind: "song", trackId: 7 });
    expect(returned.project.songs[0].tracks[0].clips[0]).toMatchObject({ start_bars: 3, length_bars: 2, canvas_y: 80, transpose: 5 });
  });

  it("copies independent content while repeats share content and durations survive meter changes", () => {
    const original = createSong(normalizeProjectDocument(base()), { name: "Second" }).project;
    original.songs[1].time_signature = [3, 4];
    const copied = transferPlacement(original, { source: { kind: "song", songId: 1, trackId: 7, clipId: 1 },
      target: { kind: "song", songId: 2, startBeats: 3, y: 44 }, mode: "copy" });
    expect(copied.project.patterns).toHaveLength(3);
    expect(copied.project.songs[1].tracks[0].clips[0]).toMatchObject({ length_bars: 8 / 3, start_bars: 1, canvas_y: 44 });
    expect(copied.project.songs[1].tracks[0].clips[0].pattern_id).not.toBe(10);
    const repeat = transferPlacement(original, { source: { kind: "song", songId: 1, trackId: 7, clipId: 1 },
      target: { kind: "song", songId: 1, startBeats: 16, y: 10 }, mode: "repeat" });
    expect(repeat.project.patterns).toHaveLength(2);
    expect(repeat.project.songs[0].tracks[0].clips.map(({ pattern_id }) => pattern_id)).toEqual([10, 10]);
    expect(addLoosePhrase(original, 10, { x: 8, y: 9 }).loose_placements).toHaveLength(2);
  });

  it("preserves audio fades and rejects locked or unresolved routing without changing the input", () => {
    const project = createSong(normalizeProjectDocument(base())).project;
    project.songs[1].time_signature = [3, 4];
    const audio = { ...project, songs: project.songs.map((song, index) => index ? song : ({ ...song, tracks: song.tracks.map((track) => ({
      ...track, clips: track.clips.map((clip) => ({ ...clip, pattern_id: undefined, audio: "file(\"take.wav\")", fade_in_beats: 2, fade_out_beats: 1 })) })) })) };
    const moved = transferPlacement(audio, { source: { kind: "song", songId: 1, trackId: 7, clipId: 1 },
      target: { kind: "song", songId: 2, startBeats: 6, y: 30 }, mode: "move" });
    expect(moved.project.songs[1].tracks[0].clips[0]).toMatchObject({ audio: "file(\"take.wav\")", length_bars: 8 / 3,
      fade_in_beats: 2, fade_out_beats: 1 });
    const locked = { ...audio, songs: audio.songs.map((song, index) => index ? song : ({ ...song, tracks: song.tracks.map((track) => ({ ...track, locked: true })) })) };
    const input = { source: { kind: "song" as const, songId: 1, trackId: 7, clipId: 1 },
      target: { kind: "loose" as const, position: { x: 3, y: 4 } }, mode: "move" as const };
    const denied = transferPlacement(locked, input);
    expect(denied.project).toBe(locked);
    expect(denied.error).toMatch(/locked/);
    const routed = { ...audio, songs: audio.songs.map((song, index) => index ? song : ({ ...song,
      tracks: song.tracks.map((track) => ({ ...track, sends: [{ bus: "Aux", gain: 1 }] })) })) };
    const blocked = transferPlacement(routed, { ...input, target: { kind: "song", songId: 2, startBeats: 0, y: 3 } });
    expect(blocked.project).toBe(routed);
    expect(blocked.error).toMatch(/routing/);
    const loose = transferPlacement(audio, input);
    const missing = { ...loose.project, songs: loose.project.songs.map((song, index) => index ? song : ({ ...song, tracks: [] })) };
    const unresolved = transferPlacement(missing, { source: loose.selection!, target: { kind: "song", songId: 2, startBeats: 0, y: 3 }, mode: "move" });
    expect(unresolved.project).toBe(missing);
    expect(unresolved.error).toMatch(/routing track/);
  });
});

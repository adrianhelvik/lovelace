import { describe, expect, it } from "vitest";
import type { ProjectDocument, Session } from "./types";
import { importParsedSession, importAudio } from "./fileImport";

const imported = (): Session => ({
  bpm: 90, time_signature: [4, 4],
  instruments: [{ id: 1, name: "Keys", expression: "sine(@pitch)", kind: "melodic" }],
  patterns: [{ id: 1, name: "Hook", notes: [{ pitch: 60, start_beats: 0, length_beats: 1, velocity: 1 }], length_beats: 4, instrument_id: 1, canvas_position: { x: 10, y: 20 } }],
  tracks: [
    { id: 1, name: "Band", instrument: "sine(@pitch)", clips: [], is_group: true },
    { id: 2, name: "Keys", instrument: "sine(@pitch)", group_id: 1, clips: [{ id: 1, start_bars: 1, length_bars: 1, notes: [], pattern_id: 1 }] },
  ],
});

const project = (): ProjectDocument => ({
  schema_version: 2, next_song_id: 3, imports: [], graph_synths: [],
  instruments: [{ id: 1, name: "Existing", expression: "square(@pitch)", kind: "melodic" }],
  patterns: [{ id: 1, name: "Existing", notes: [], length_beats: 4, instrument_id: 1, canvas_position: { x: 0, y: 0 } }],
  songs: [
    { id: 1, name: "One", canvas_position: { x: 0, y: 200 }, bpm: 120, time_signature: [4, 4], tracks: [{ id: 1, name: "Locked", instrument: "sine(@pitch)", locked: true, clips: [] }] },
    { id: 2, name: "Two", canvas_position: { x: 300, y: 200 }, bpm: 100, time_signature: [4, 4], tracks: [{ id: 1, name: "Open", instrument: "sine(@pitch)", clips: [] }] },
  ],
});

describe("explicit file import destinations", () => {
  it("imports MIDI assets onto canvas without adding song clips or colliding IDs", () => {
    const before = project();
    const result = importParsedSession(before, imported(), { kind: "canvas", position: { x: 400, y: 80 }, bpm: 120 });
    expect(result.songs).toEqual(before.songs);
    expect(result.patterns.map(({ id }) => id)).toEqual([1, 2]);
    expect(result.instruments.map(({ id }) => id)).toEqual([1, 2]);
    expect(result.patterns[0]).toEqual(before.patterns[0]);
    expect(result.patterns[1]).toMatchObject({ id: 2, instrument_id: 2, canvas_position: { x: 400, y: 80 } });
    expect(result.loose_placements).toHaveLength(2);
    expect(result.loose_placements?.[1]).toMatchObject({ canvas_position: { x: 448, y: 80 }, beats_per_bar: 4,
      clip: { pattern_id: 2, start_bars: 0, length_bars: 1 } });
  });

  it("creates canvas occurrences in an explicit empty project and preserves imported clip transforms", () => {
    const before = { ...project(), loose_placements: [] };
    const source = imported();
    source.tracks[1]!.clips[0] = { ...source.tracks[1]!.clips[0]!, length_bars: 3, muted: true, gain: .4, transpose: 7, loop: true };
    const result = importParsedSession(before, source, { kind: "canvas", position: { x: 400, y: 80 }, bpm: 120 });
    expect(result.loose_placements).toHaveLength(1);
    expect(result.loose_placements![0]!.clip).toMatchObject({ pattern_id: 2, length_bars: 3, muted: true, gain: .4, transpose: 7, loop: true });
    expect(result.songs).toEqual(before.songs);
  });

  it("imports into an inactive song with offset and preserves folder relationships", () => {
    const before = project();
    const result = importParsedSession(before, imported(), { kind: "song", songId: 2, offsetBars: 3 });
    expect(result.songs[0]).toEqual(before.songs[0]);
    const added = result.songs[1]!.tracks.slice(1);
    expect(added).toHaveLength(2);
    expect(added[1]!.group_id).toBe(added[0]!.id);
    expect(added[1]!.clips[0]).toMatchObject({ start_bars: 4, pattern_id: 2 });
  });

  it("anchors imported MIDI and WAV clips at a song region drop position", () => {
    const midi = importParsedSession(project(), imported(), { kind: "song", songId: 2, offsetBars: 2.25, y: 93 });
    const midiClip = midi.songs[1]!.tracks[midi.songs[1]!.tracks.length - 1]!.clips[0]!;
    expect(midiClip).toMatchObject({ start_bars: 3.25, canvas_y: 93 });
    const wav = importAudio(project(), "take.wav", 2, { kind: "song", songId: 2, offsetBars: 2.25, y: 93 });
    const wavClip = wav.songs[1]!.tracks[wav.songs[1]!.tracks.length - 1]!.clips[0]!;
    expect(wavClip).toMatchObject({ start_bars: 2.25, canvas_y: 93 });
  });

  it("preserves musical beat spans across different time signatures", () => {
    const source = { ...imported(), time_signature: [3, 4] as [number, number] };
    const result = importParsedSession(project(), source, { kind: "song", songId: 2, offsetBars: 3 });
    const tracks = result.songs[1]!.tracks;
    const clip = tracks[tracks.length - 1]!.clips[0]!;
    expect(clip.start_bars).toBe(3.75);
    expect(clip.length_bars).toBe(0.75);
  });

  it("rejects a locked lane without mutating the source project", () => {
    const before = project();
    expect(() => importParsedSession(before, imported(), { kind: "lane", songId: 1, trackId: 1 })).toThrow("cannot accept");
    expect(before).toEqual(project());
  });

  it("rejects ambiguous track IDs and dangling groups without mutating the project", () => {
    const before = project();
    const duplicate = imported(); duplicate.tracks[1]!.id = duplicate.tracks[0]!.id;
    expect(() => importParsedSession(before, duplicate, { kind: "song", songId: 2 })).toThrow("Duplicate imported track ID");
    const dangling = imported(); dangling.tracks[1]!.group_id = 999;
    expect(() => importParsedSession(before, dangling, { kind: "song", songId: 2 })).toThrow("references missing group");
    expect(before).toEqual(project());
  });

  it("creates a canvas WAV phrase and occurrence using destination tempo", () => {
    const before = project();
    const result = importAudio(before, 'takes/a "quote".wav', 3, { kind: "canvas", position: { x: 44, y: 55 }, bpm: 100 });
    expect(result.songs).toEqual(before.songs);
    expect(result.patterns[result.patterns.length - 1]).toMatchObject({ length_beats: 5, canvas_position: { x: 44, y: 55 }, audio: 'file("takes/a \\"quote\\".wav")' });
    expect(result.loose_placements?.[result.loose_placements.length - 1]).toMatchObject({ canvas_position: { x: 44, y: 55 }, clip: { pattern_id: 2, length_bars: 1.25 } });
  });

  it("makes a loop follow the song's tempo and sizes it in the loop's beats", () => {
    const result = importAudio(project(), "loop.wav", 3.83, { kind: "song", songId: 2 }, { tempo: 128, markers: [{ at: 0.08, beat: 0 }] });
    const clip = result.songs[1]!.tracks[result.songs[1]!.tracks.length - 1]!.clips[0]!;
    expect(clip.audio).toBe('follow(file("loop.wav"), tempo: 128, markers: [{ at: 0.08, beat: 0 }])');
    expect(clip.length_bars).toBeCloseTo(2, 9);
    expect(result.patterns[result.patterns.length - 1]!.length_beats).toBeCloseTo(8, 9);
  });

  it("does not create loose occurrences for song imports in an explicit project", () => {
    const before = { ...project(), loose_placements: [] };
    expect(importParsedSession(before, imported(), { kind: "song", songId: 2 }).loose_placements).toEqual([]);
    expect(importAudio(before, "take.wav", 2, { kind: "song", songId: 2 }).loose_placements).toEqual([]);
  });
});

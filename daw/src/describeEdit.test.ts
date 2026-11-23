import { describe, expect, it } from "vitest";
import { describeEdit } from "./describeEdit";
import type { ProjectDocument, SongDocument } from "./types";

function project(): ProjectDocument {
  const song: SongDocument = { id: 1, name: "Song 1", canvas_position: { x: 0, y: 0 }, bpm: 120, time_signature: [4, 4],
    tracks: [{ id: 1, name: "Saw Bass", instrument: "saw(@pitch)", volume: 1, pan: 0, clips: [{ id: 1, start_bars: 0, length_bars: 4, notes: [], pattern_id: 1 }] }] };
  return { schema_version: 2, imports: [], graph_synths: [], next_song_id: 2, songs: [song],
    instruments: [{ id: 1, name: "Saw Bass", expression: "saw(@pitch)", kind: "melodic" }],
    patterns: [{ id: 1, name: "Phrase 1", notes: [], length_beats: 16, instrument_id: 1 }] };
}
function editTrack(base: ProjectDocument, change: object): ProjectDocument {
  return { ...base, songs: base.songs.map((song) => ({ ...song, tracks: song.tracks.map((track) => ({ ...track, ...change })) })) };
}

describe("describeEdit", () => {
  it("names a fader move by its track", () => {
    const before = project();
    expect(describeEdit(before, editTrack(before, { volume: 0.5 }))).toBe("Saw Bass volume");
    expect(describeEdit(before, editTrack(before, { pan: -0.4 }))).toBe("Saw Bass pan");
    expect(describeEdit(before, editTrack(before, { muted: true }))).toBe("Saw Bass mute");
  });

  it("reads the same in both directions, so undo and redo can share it", () => {
    const before = project();
    const after = editTrack(before, { effects: [{ type: "reverb", params: {} }] });
    expect(describeEdit(before, after)).toBe("Saw Bass effects");
    expect(describeEdit(after, before)).toBe("Saw Bass effects");
  });

  it("names a note edit by its phrase, not by every clip that plays it", () => {
    const before = project();
    const notes = [{ pitch: 40, start_beats: 0, length_beats: 1, velocity: 100 }];
    const after = { ...editTrack(before, { clips: [{ ...before.songs[0]!.tracks[0]!.clips[0]!, notes }] }),
      patterns: [{ ...before.patterns[0]!, notes }] };
    expect(describeEdit(before, after)).toBe("Phrase 1 notes");
  });

  it("never says just Edit", () => {
    const before = project();
    const twoPhrases = { ...before, patterns: [...before.patterns, { id: 2, name: "Phrase 2", notes: [], length_beats: 16, instrument_id: 1 }] };
    const notes = [{ pitch: 40, start_beats: 0, length_beats: 1, velocity: 100 }];
    const bothEdited = { ...twoPhrases, patterns: twoPhrases.patterns.map((p) => ({ ...p, notes })) };
    expect(describeEdit(twoPhrases, bothEdited)).toBe("Phrase 1 and Phrase 2 notes");
    const graph = { ...before, graph_synths: [{ id: 1, name: "Graph" }] } as unknown as typeof before;
    expect(describeEdit(before, graph)).toBe("Project settings");
    expect(describeEdit(before, structuredClone(before))).toBeNull();
  });

  it("names a variation by the phrase it came from", () => {
    const before = project();
    const after = { ...before, patterns: [...before.patterns, { ...before.patterns[0]!, id: 2, name: "Phrase 1 variation" }] };
    expect(describeEdit(before, after)).toBe("Make variation of Phrase 1");
  });

  it("names added tracks, phrases, songs and tempo", () => {
    const before = project();
    const song = before.songs[0]!;
    expect(describeEdit(before, { ...before, songs: [{ ...song, tracks: [...song.tracks, { id: 2, name: "Synth Kick", instrument: "kick()", clips: [] }] }] }))
      .toBe("Add track Synth Kick");
    expect(describeEdit(before, { ...before, patterns: [...before.patterns, { id: 2, name: "Phrase 2", notes: [], length_beats: 16 }] }))
      .toBe("New phrase Phrase 2");
    expect(describeEdit(before, { ...before, songs: [...before.songs, { ...song, id: 2, name: "Song 2" }] })).toBe("Add song Song 2");
    expect(describeEdit(before, { ...before, songs: [{ ...song, bpm: 128 }] })).toBe("Tempo");
  });

  it("has no name for a step that changed nothing", () => {
    const before = project();
    expect(describeEdit(before, { ...before })).toBeNull();
  });
});

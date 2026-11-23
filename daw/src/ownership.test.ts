import { describe, expect, it } from "vitest";
import { giveEachPlaceItsOwnMaterial } from "./ownership";
import type { Clip, ProjectDocument, SongDocument, Track } from "./types";

const clip = (id: number, patternId: number, start = 0): Clip => ({ id, start_bars: start, length_bars: 1, notes: [], pattern_id: patternId });
const track = (id: number, clips: Clip[]): Track => ({ id, name: `Track ${id}`, instrument: "sine(@pitch)", clips });
const song = (id: number, tracks: Track[]): SongDocument => ({ id, name: `Song ${id}`, canvas_position: { x: 0, y: 0 }, bpm: 120, time_signature: [4, 4], tracks });

function project(songs: SongDocument[], extra: Partial<ProjectDocument> = {}): ProjectDocument {
  return {
    schema_version: 2, imports: [], graph_synths: [], next_song_id: 9, loose_placements: [],
    patterns: [{ id: 1, name: "Riff", notes: [{ pitch: 60, start_beats: 0, length_beats: 1, velocity: 0.8 }], length_beats: 4, instrument_id: 1 }],
    instruments: [{ id: 1, name: "Pluck", expression: "pluck(@pitch)", kind: "melodic" }],
    songs, ...extra,
  };
}

const phraseOf = (p: ProjectDocument, songId: number, trackId: number) =>
  p.patterns.find((phrase) => phrase.id === p.songs.find((s) => s.id === songId)!.tracks.find((t) => t.id === trackId)!.clips[0]!.pattern_id)!;

describe("each song owns what it plays", () => {
  it("keeps repeats of a phrase on one track as one phrase with one sound", () => {
    const one = project([song(1, [track(1, [clip(1, 1), clip(2, 1, 1)])])]);
    expect(giveEachPlaceItsOwnMaterial(one)).toBe(one);
  });

  it("gives a duplicated track its own phrase and its own sound, and leaves the original as it was", () => {
    const before = project([song(1, [track(1, [clip(1, 1)])])]);
    const after = project([song(1, [track(1, [clip(1, 1)]), track(2, [clip(2, 1)])])]);
    const owned = giveEachPlaceItsOwnMaterial(after, before);
    const original = phraseOf(owned, 1, 1);
    const copy = phraseOf(owned, 1, 2);
    expect(original.id).toBe(1);
    expect(original.instrument_id).toBe(1);
    expect(copy.id).not.toBe(1);
    expect(copy.notes).toEqual(original.notes);
    expect(copy.instrument_id).not.toBe(1);
    expect(owned.instruments.find((i) => i.id === copy.instrument_id)).toMatchObject({ name: "Pluck", expression: "pluck(@pitch)" });
  });

  it("gives a phrase pasted into another song its own copy, whichever song comes first", () => {
    const before = project([song(1, []), song(2, [track(5, [clip(1, 1)])])]);
    const after = project([song(1, [track(3, [clip(9, 1)])]), song(2, [track(5, [clip(1, 1)])])]);
    const owned = giveEachPlaceItsOwnMaterial(after, before);
    expect(phraseOf(owned, 2, 5).id).toBe(1);
    expect(phraseOf(owned, 1, 3).id).not.toBe(1);
    expect(phraseOf(owned, 1, 3).instrument_id).not.toBe(phraseOf(owned, 2, 5).instrument_id);
  });

  it("gives two tracks that pick the same sound a sound each", () => {
    const shared = project([song(1, [track(1, [clip(1, 1)]), track(2, [clip(2, 2)])])], {
      patterns: [
        { id: 1, name: "A", notes: [], length_beats: 4, instrument_id: 1 },
        { id: 2, name: "B", notes: [], length_beats: 4, instrument_id: 1 },
      ],
    });
    const owned = giveEachPlaceItsOwnMaterial(shared);
    expect(phraseOf(owned, 1, 1).instrument_id).not.toBe(phraseOf(owned, 1, 2).instrument_id);
  });

  it("lets the phrases of one track share its sound", () => {
    const one = project([song(1, [track(1, [clip(1, 1), clip(2, 2, 1)])])], {
      patterns: [
        { id: 1, name: "A", notes: [], length_beats: 4, instrument_id: 1 },
        { id: 2, name: "B", notes: [], length_beats: 4, instrument_id: 1 },
      ],
    });
    expect(giveEachPlaceItsOwnMaterial(one)).toBe(one);
  });

  it("never plays a library sound: a phrase that uses one gets a copy, and the library keeps it", () => {
    const fromLibrary = project([song(1, [track(1, [clip(1, 1)])])], {
      instruments: [{ id: 1, name: "Pluck", expression: "pluck(@pitch)", kind: "melodic", library: true }],
    });
    const owned = giveEachPlaceItsOwnMaterial(fromLibrary);
    expect(phraseOf(owned, 1, 1).instrument_id).not.toBe(1);
    expect(owned.instruments.find((i) => i.id === 1)).toMatchObject({ library: true });
    expect(owned.instruments.find((i) => i.id === phraseOf(owned, 1, 1).instrument_id)?.library).toBeUndefined();
  });

  it("gives a canvas card of a phrase that is also in a song its own phrase", () => {
    const both = project([song(1, [track(1, [clip(1, 1)])])], {
      loose_placements: [{ id: 1, canvas_position: { x: 0, y: 0 }, beats_per_bar: 4, clip: clip(7, 1) }],
    });
    const owned = giveEachPlaceItsOwnMaterial(both);
    expect(owned.loose_placements![0]!.clip.pattern_id).not.toBe(1);
    expect(phraseOf(owned, 1, 1).id).toBe(1);
  });
});

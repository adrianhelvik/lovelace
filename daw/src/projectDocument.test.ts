import { describe, expect, it } from "vitest";

import type { ProjectDocument, Session } from "./types";
import {
  commitSongSession,
  createSong,
  deleteInstrument,
  deletePhrase,
  deleteSong,
  duplicateInstrument,
  duplicateSong,
  instrumentUses,
  migrateSessionToProject,
  moveSong,
  normalizeProjectDocument,
  phraseUses,
  projectSongSession,
  removeLooseCard,
  renameSong,
  validateProjectDocument,
} from "./projectDocument";

const legacy: Session = {
  bpm: 98,
  time_signature: [3, 4],
  title: "Album",
  author: "Ada",
  imports: [{ path: "kit", names: ["kick"] }],
  graph_synths: [{ name: "voice", out: "sine(@pitch)" }],
  effect_chains: [{ id: 8, source_name: "Wide", effects: [] }],
  preserved: { song_name: "Opening", regions: [] },
  tracks: [{
    id: 4,
    name: "Lead",
    instrument: "saw(@pitch)",
    effect_chain_id: 8,
    clips: [{ id: 7, start_bars: 0, length_bars: 2, notes: [{ pitch: 60, start_beats: 0, length_beats: 1, velocity: 0.8 }] }],
  }],
};

describe("ProjectDocument", () => {
  it("migrates one legacy session without retaining a second active Session", () => {
    const project = migrateSessionToProject(legacy);
    expect(project).toMatchObject({ schema_version: 2, title: "Album", author: "Ada", next_song_id: 2 });
    expect(project.songs).toHaveLength(1);
    expect(project.songs[0]).toMatchObject({ id: 1, name: "Opening", canvas_position: { x: 0, y: 154 }, bpm: 98, time_signature: [3, 4] });
    expect(project.songs[0]!.effect_chains).toEqual(legacy.effect_chains);
    expect(project.songs[0]!.preserved).toEqual(legacy.preserved);
    expect(project.imports).toEqual(legacy.imports);
    expect(project.graph_synths).toEqual(legacy.graph_synths);
    expect(project).not.toHaveProperty("tracks");
  });

  it("places a migrated song below legacy phrases without rewriting explicit project positions", () => {
    const migrated = migrateSessionToProject({
      ...legacy,
      patterns: [{ id: 20, name: "High", notes: [], length_beats: 4, canvas_position: { x: 80, y: 300 } }],
    });
    expect(migrated.songs[0]?.canvas_position).toEqual({ x: 80, y: 454 });
    const explicit = { ...migrated, songs: [{ ...migrated.songs[0]!, canvas_position: { x: 0, y: 0 } }] };
    expect(normalizeProjectDocument(explicit).songs[0]?.canvas_position).toEqual({ x: 0, y: 0 });
  });

  it("projects and commits shared phrase authority while keeping other songs local", () => {
    const first = migrateSessionToProject(legacy);
    const created = createSong(first, { name: "Second" });
    const secondBefore = created.project.songs[1];
    const projected = projectSongSession(created.project, 1)!;
    const phrase = projected.patterns![0]!;
    const notes = [{ pitch: 72, start_beats: 0, length_beats: 2, velocity: 1 }];
    const changed: Session = {
      ...projected,
      bpm: 110,
      patterns: projected.patterns!.map((item) => item.id === phrase.id ? { ...item, notes, length_beats: 6 } : item),
    };
    const committed = commitSongSession(created.project, 1, changed);
    expect(committed.songs[0]?.bpm).toBe(110);
    expect(committed.songs[1]).toBe(secondBefore);
    expect(committed.patterns.find(({ id }) => id === phrase.id)?.notes).toBe(notes);
    const placement = projectSongSession(committed, 1)!.tracks[0]!.clips[0]!;
    expect(placement.notes).toBe(notes);
    expect(placement.loop_unit_beats).toBe(6);
  });

  it("updates inherited occurrence names across songs and free canvas while preserving overrides", () => {
    const base = migrateSessionToProject({ ...legacy, patterns: [{ id: 20, name: "Old", notes: [], length_beats: 4,
      canvas_position: { x: 20, y: 20 } }] });
    const withSong = createSong(base).project;
    const withNames: ProjectDocument = { ...withSong,
      loose_placements: [{ id: 1, canvas_position: { x: 1, y: 2 }, beats_per_bar: 4,
        clip: { id: 1, start_bars: 0, length_bars: 1, notes: [], pattern_id: 20, name: "Old" } },
      { id: 2, canvas_position: { x: 3, y: 4 }, beats_per_bar: 4,
        clip: { id: 2, start_bars: 0, length_bars: 1, notes: [], pattern_id: 20, name: "Custom" } }],
      songs: withSong.songs.map((song, index) => index ? { ...song, tracks: [{ id: 1, name: "Other", instrument: "sine(@pitch)",
        clips: [{ id: 9, start_bars: 0, length_bars: 1, notes: [], pattern_id: 20, name: "Old" }] }] } : song) };
    const session = projectSongSession(withNames, 1)!;
    const renamed = commitSongSession(withNames, 1, { ...session, patterns: session.patterns!.map((pattern) => pattern.id === 20
      ? { ...pattern, name: "New" } : pattern) });
    expect(renamed.loose_placements?.map((placement) => placement.clip.name)).toEqual(["New", "Custom"]);
    expect(renamed.songs[1]?.tracks[0]?.clips[0]?.name).toBe("New");
  });

  it("creates, renames, and moves songs with monotonic ids", () => {
    const base = migrateSessionToProject(legacy);
    const created = createSong({ ...base, next_song_id: 9 }, { name: "Sketch", canvasPosition: { x: 10, y: 20 } });
    expect(created.songId).toBe(9);
    expect(created.project.next_song_id).toBe(10);
    const renamed = renameSong(created.project, 9, "Finale");
    const moved = moveSong(renamed, 9, { x: 40, y: 50 });
    expect(moved.songs[1]).toMatchObject({ id: 9, name: "Finale", canvas_position: { x: 40, y: 50 } });
  });

  it("repairs legacy shared references while validation reports them before normalization", () => {
    const base = migrateSessionToProject(legacy);
    const malformed = {
      ...base,
      next_song_id: 1,
      patterns: base.patterns.map((phrase) => ({ ...phrase, instrument_id: 999 })),
      songs: [{ ...base.songs[0]!, effect_chains: [], tracks: base.songs[0]!.tracks.map((track) => ({
        ...track,
        clips: [...track.clips, { id: 99, pattern_id: 888, start_bars: 0, length_bars: 1, notes: [] }],
      })) }],
    } satisfies ProjectDocument;
    expect(validateProjectDocument(malformed).map(({ kind }) => kind).sort()).toEqual([
      "dangling_effect_chain", "dangling_instrument", "dangling_pattern", "invalid_next_song_id",
    ]);
    const normalized = normalizeProjectDocument(malformed);
    expect(normalized.next_song_id).toBe(2);
    expect(normalizeProjectDocument(normalized)).toBe(normalized);
    expect(validateProjectDocument(normalized).map(({ kind }) => kind)).toEqual(["dangling_effect_chain"]);
  });

  it("normalizes standalone clips across every song with globally unique phrase ids", () => {
    const raw: ProjectDocument = {
      schema_version: 2,
      title: "Legacy set",
      patterns: [],
      instruments: [],
      imports: [],
      graph_synths: [],
      next_song_id: 3,
      songs: [1, 2].map((id) => ({
        id,
        name: `Song ${id}`,
        canvas_position: { x: id * 20, y: id * 30 },
        bpm: 120,
        time_signature: [4, 4] as [number, number],
        buses: [{ id: 4, name: `bus_${id}`, inputs: [7] }],
        tracks: [{
          id: 7,
          name: `Track ${id}`,
          instrument: "saw(@pitch)",
          sends: [{ bus: `bus_${id}` }],
          clips: [{ id: 1, start_bars: 0, length_bars: 1, notes: [{ pitch: 59 + id, start_beats: 0, length_beats: 1, velocity: 0.8 }] }],
        }],
      })),
    };

    const normalized = normalizeProjectDocument(raw);
    const firstPhrase = normalized.songs[0]!.tracks[0]!.clips[0]!.pattern_id;
    const secondPhrase = normalized.songs[1]!.tracks[0]!.clips[0]!.pattern_id;
    expect(firstPhrase).toBeDefined();
    expect(secondPhrase).toBeDefined();
    expect(firstPhrase).not.toBe(secondPhrase);
    expect(normalized.patterns.map(({ id }) => id)).toEqual([firstPhrase, secondPhrase]);
    // Each song's track plays a sound of its own, though they read the same.
    expect(normalized.instruments).toHaveLength(2);
    expect(normalized.songs[1]?.tracks[0]?.sends).toEqual([{ bus: "bus_2" }]);
    expect(normalized.songs[1]?.buses).toEqual([{ id: 4, name: "bus_2", inputs: [7] }]);
    expect(normalizeProjectDocument(normalized)).toBe(normalized);
  });

  it("keeps existing shared references and ids stable while normalizing another song", () => {
    const sharedNote = { pitch: 64, start_beats: 0, length_beats: 1, velocity: 1 };
    const raw: ProjectDocument = {
      schema_version: 2,
      patterns: [{ id: 40, name: "Shared", notes: [sharedNote], length_beats: 4, instrument_id: 20, canvas_position: { x: 8, y: 9 } }],
      instruments: [{ id: 20, name: "Shared sound", expression: "sine(@pitch)", kind: "melodic" }],
      imports: [], graph_synths: [], next_song_id: 3,
      songs: [{
        id: 1, name: "Linked", canvas_position: { x: 0, y: 0 }, bpm: 120, time_signature: [4, 4],
        tracks: [{ id: 1, name: "One", instrument: "legacy()", clips: [{ id: 1, pattern_id: 40, loop_unit_beats: 4, start_bars: 0, length_bars: 1, notes: [sharedNote] }] }],
      }, {
        id: 2, name: "Raw", canvas_position: { x: 200, y: 0 }, bpm: 90, time_signature: [4, 4],
        tracks: [{ id: 1, name: "Two", instrument: "square(@pitch)", clips: [{ id: 1, start_bars: 2, length_bars: 1, notes: [] }] }],
      }],
    };
    const normalized = normalizeProjectDocument(raw);
    expect(normalized.songs[0]?.tracks[0]?.clips[0]?.pattern_id).toBe(40);
    expect(normalized.patterns.find(({ id }) => id === 40)?.instrument_id).toBe(20);
    expect(normalized.songs[1]?.tracks[0]?.clips[0]?.pattern_id).toBe(41);
    expect(normalized.instruments.find(({ id }) => id === 20)?.expression).toBe("sine(@pitch)");
  });
});

describe("deleting and duplicating canvas items", () => {
  const note = { pitch: 60, start_beats: 0, length_beats: 1, velocity: 1 };
  function canvasProject(): ProjectDocument {
    return normalizeProjectDocument({
      schema_version: 2,
      patterns: [
        { id: 1, name: "Hook", notes: [note], length_beats: 4, instrument_id: 10, canvas_position: { x: 0, y: 0 } },
        { id: 2, name: "Bass", notes: [note], length_beats: 4, instrument_id: 10, canvas_position: { x: 0, y: 0 } },
        { id: 3, name: "Only in B", notes: [note], length_beats: 4, instrument_id: 11, canvas_position: { x: 0, y: 0 } },
        { id: 4, name: "Hook", notes: [note], length_beats: 4, instrument_id: 13, canvas_position: { x: 0, y: 0 } },
      ],
      instruments: [
        { id: 10, name: "Keys", expression: "sine(@pitch)", kind: "melodic" },
        { id: 11, name: "Pad", expression: "saw(@pitch)", kind: "melodic" },
        { id: 12, name: "Unused", expression: "square(@pitch)", kind: "melodic", library: true },
        { id: 13, name: "Keys", expression: "sine(@pitch)", kind: "melodic" },
      ],
      imports: [], graph_synths: [], next_song_id: 3,
      songs: [{
        id: 1, name: "Song A", canvas_position: { x: 0, y: 300 }, bpm: 120, time_signature: [4, 4],
        tracks: [{ id: 1, name: "Keys", instrument: "sine(@pitch)", clips: [
          { id: 1, pattern_id: 1, loop_unit_beats: 4, start_bars: 0, length_bars: 1, notes: [note], name: "Hook" },
          { id: 2, pattern_id: 1, loop_unit_beats: 4, start_bars: 1, length_bars: 1, notes: [note], name: "Hook" },
          { id: 3, pattern_id: 2, loop_unit_beats: 4, start_bars: 2, length_bars: 1, notes: [note], name: "Bass" },
        ] }],
      }, {
        id: 2, name: "Song B", canvas_position: { x: 900, y: 300 }, bpm: 120, time_signature: [4, 4],
        tracks: [{ id: 1, name: "Pad", instrument: "saw(@pitch)", clips: [
          { id: 2, pattern_id: 3, loop_unit_beats: 4, start_bars: 1, length_bars: 1, notes: [note], name: "Only in B" },
          { id: 3, pattern_id: 3, loop_unit_beats: 4, start_bars: 2, length_bars: 1, notes: [note], name: "Only in B" },
        ] }],
      }],
      loose_placements: [
        { id: 1, canvas_position: { x: 0, y: 0 }, beats_per_bar: 4, clip: { id: 1, pattern_id: 4, loop_unit_beats: 4, start_bars: 0, length_bars: 1, notes: [note], name: "Hook" } },
        { id: 2, canvas_position: { x: 240, y: 0 }, beats_per_bar: 4, clip: { id: 2, pattern_id: 4, loop_unit_beats: 4, start_bars: 0, length_bars: 1, notes: [note], name: "Hook" } },
      ],
    });
  }

  it("counts where a phrase is used, in its song or on its cards", () => {
    expect(phraseUses(canvasProject(), 1)).toEqual({ cards: 0, clips: 2, songs: [{ id: 1, name: "Song A", clips: 2 }] });
    expect(phraseUses(canvasProject(), 4)).toEqual({ cards: 2, clips: 0, songs: [] });
  });

  it("deletes a phrase with every clip and card that plays it", () => {
    const withoutHook = deletePhrase(canvasProject(), 1);
    expect(withoutHook.patterns.map(({ id }) => id)).toEqual([2, 3, 4]);
    expect(withoutHook.songs[0]?.tracks[0]?.clips.map(({ id }) => id)).toEqual([3]);
    expect(withoutHook.songs[1]?.tracks[0]?.clips.map(({ id }) => id)).toEqual([2, 3]);
    expect(validateProjectDocument(withoutHook)).toEqual([]);
    expect(deletePhrase(canvasProject(), 4).loose_placements).toEqual([]);
  });

  it("removes one card and keeps its phrase for the other card", () => {
    const project = removeLooseCard(canvasProject(), 2);
    expect(project.loose_placements?.map(({ id }) => id)).toEqual([1]);
    expect(project.patterns.map(({ id }) => id)).toEqual([1, 2, 3, 4]);
  });

  it("deletes a song with its phrases, and keeps the phrases of other songs and the canvas", () => {
    const project = deleteSong(canvasProject(), 2);
    expect(project.songs.map(({ id }) => id)).toEqual([1]);
    expect(project.patterns.map(({ id }) => id)).toEqual([1, 2, 4]);
    expect(validateProjectDocument(project)).toEqual([]);
  });

  it("never deletes the last song", () => {
    const one = deleteSong(canvasProject(), 2);
    expect(deleteSong(one, 1)).toBe(one);
  });

  it("duplicates a song with its own copy of each phrase, so editing the copy leaves the original alone", () => {
    const before = canvasProject();
    const { project, songId } = duplicateSong(before, 2);
    const copy = project.songs.find(({ id }) => id === songId)!;
    expect(songId).toBe(3);
    expect(copy.name).toBe("Song B copy");
    expect(copy.canvas_position.y).toBeGreaterThan(before.songs[1]!.canvas_position.y);
    const copied = copy.tracks[0]!.clips.map(({ pattern_id }) => pattern_id);
    expect(copied[0]).toBe(copied[1]);
    expect(copied.some((id) => id === 3)).toBe(false);
    expect(project.patterns.find(({ id }) => id === copied[0])?.name).toBe("Only in B copy");
    // After the edit, the copy plays a sound of its own.
    const owned = normalizeProjectDocument(project, before);
    const soundOf = (id: number | undefined) => owned.patterns.find((phrase) => phrase.id === id)?.instrument_id;
    expect(soundOf(copied[0])).not.toBe(soundOf(3));
    expect(project.songs[1]).toEqual(before.songs[1]);
    expect(validateProjectDocument(project)).toEqual([]);
  });

  it("counts the phrases that use an instrument and deletes it only when none do", () => {
    const project = canvasProject();
    expect(instrumentUses(project, 10)).toBe(2);
    expect(instrumentUses(project, 12)).toBe(0);
    expect(deleteInstrument(project, 10)).toBe(project);
    expect(deleteInstrument(project, 12).instruments.map(({ id }) => id)).toEqual([10, 11, 13]);
  });

  it("duplicates an instrument as a new sound with the same expression", () => {
    const { project, instrumentId } = duplicateInstrument(canvasProject(), 11);
    expect(instrumentId).toBe(14);
    expect(project.instruments[project.instruments.length - 1]).toEqual({ id: 14, name: "Pad copy", expression: "saw(@pitch)", kind: "melodic" });
  });
});

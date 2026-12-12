import { describe, expect, it } from "vitest";
import { createSong, migrateSessionToProject, projectSongSession } from "./projectDocument";
import { importSongSession } from "./songImport";
import type { Session } from "./types";

const session = (pitch = 60): Session => ({ bpm: 120, time_signature: [4, 4], title: "Project title",
  tracks: [{ id: 1, name: "Lane", instrument: "sine(@pitch)", clips: [{ id: 1, start_bars: 0, length_bars: 1,
    notes: [{ pitch, start_beats: 0, length_beats: 1, velocity: 0.8 }] }] }] });

function project() {
  const original = migrateSessionToProject(session());
  const added = createSong(original, { name: "Second song" });
  return { ...added.project, songs: added.project.songs.map((song) => song.id === added.songId
    ? { ...song, tracks: original.songs[0]!.tracks } : song) };
}

describe("source import into one song", () => {
  it("remaps colliding asset IDs while preserving inactive song sound and project metadata", () => {
    const before = project();
    const inactive = projectSongSession(before, 2)!;
    const result = importSongSession(before, 1, { ...session(72), title: "Imported title", bpm: 93 });
    expect(result.songs[1]).toBe(before.songs[1]);
    expect(result.title).toBe("Project title");
    expect(result.songs[0]!.name).toBe(before.songs[0]!.name);
    expect(result.songs[0]?.bpm).toBe(93);
    const after = projectSongSession(result, 2)!;
    expect(after.tracks).toEqual(inactive.tracks);
    expect(projectSongSession(result, 1)!.tracks[0]?.clips[0]?.notes[0]?.pitch).toBe(72);
    expect(result.songs[0]!.tracks[0]!.clips[0]!.pattern_id).not.toBe(before.songs[1]!.tracks[0]!.clips[0]!.pattern_id);
    expect(result.patterns[0]).toBe(before.patterns[0]);
    expect(result.instruments[0]).toBe(before.instruments[0]);
  });

  it("rejects conflicting named synths and imports without mutating the original", () => {
    const before = { ...project(), graph_synths: [{ name: "Lead", out: "sine(@pitch)" }], imports: [{ path: "a", names: ["Voice"] }] };
    const frozen = structuredClone(before);
    expect(() => importSongSession(before, 1, { ...session(), graph_synths: [{ name: "Lead", out: "saw(@pitch)" }] })).toThrow("different definition");
    expect(() => importSongSession(before, 1, { ...session(), imports: [{ path: "b", names: ["Voice"] }] })).toThrow("already belongs");
    expect(before).toEqual(frozen);
  });

  it("merges compatible dependencies and keeps local routing intact", () => {
    const before = { ...project(), imports: [{ path: "a", names: ["One"] }] };
    const imported = { ...session(), imports: [{ path: "a", names: ["Two"] }],
      effect_chains: [{ id: 5, name: "Rack", effects: [] }], preserved: { song_name: "imported", regions: [] } };
    const result = importSongSession(before, 1, imported);
    expect(result.imports).toEqual([{ path: "a", names: ["One", "Two"] }]);
    expect(result.songs[0]!.effect_chains).toEqual(imported.effect_chains);
    expect(result.songs[0]!.preserved).toEqual(imported.preserved);
    expect(before.imports[0]?.names).toEqual(["One"]);
  });

  it("preserves picture when applying replacement song source", () => {
    const video = { source: "documentsize 1280x720\ntimeline duration=4s fps=24\n", path: "/art/Opening.strok" };
    const original = project();
    const before = {
      ...original,
      songs: original.songs.map((song) => song.id === 1 ? { ...song, video } : song),
    };
    const result = importSongSession(before, 1, session(72));
    expect(result.songs[0]?.video).toBe(video);
    expect(result.songs[1]).not.toHaveProperty("video");
  });
});

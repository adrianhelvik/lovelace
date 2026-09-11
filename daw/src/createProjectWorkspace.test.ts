import { describe, expect, it } from "vitest";

import { createProjectWorkspace } from "./createProjectWorkspace";
import { createSong, migrateSessionToProject } from "./projectDocument";
import type { ProjectDocument, Session } from "./types";

const legacy: Session = {
  bpm: 120,
  time_signature: [4, 4],
  title: "Suite",
  tracks: [{
    id: 1,
    name: "Lead",
    instrument: "saw(@pitch)",
    clips: [{
      id: 1,
      start_bars: 0,
      length_bars: 1,
      notes: [{ pitch: 60, start_beats: 0, length_beats: 1, velocity: 0.8 }],
    }],
  }],
};

function twoSongs(): ProjectDocument {
  const first = migrateSessionToProject(legacy);
  const second = createSong(first, { name: "Second" });
  return {
    ...second.project,
    songs: second.project.songs.map((song) => song.id === second.songId
      ? { ...song, bpm: 90, tracks: [{ id: 2, name: "Bass", instrument: "square(@pitch)", clips: [] }] }
      : song),
  };
}

describe("createProjectWorkspace", () => {
  it("keeps song selection navigational and clean", () => {
    const workspace = createProjectWorkspace();
    workspace.resetProject(twoSongs(), 1);
    const canonical = workspace.project();

    expect(workspace.selectSong(2)).toBe(true);
    expect(workspace.activeSongId()).toBe(2);
    expect(workspace.session()?.bpm).toBe(90);
    expect(workspace.project()).toBe(canonical);
    expect(workspace.history.isDirty()).toBe(false);
    expect(workspace.selectSong(999)).toBe(false);
    expect(workspace.activeSongId()).toBe(2);
  });

  it("undoes a full-project edit after switching to another song", () => {
    const workspace = createProjectWorkspace();
    workspace.resetProject(twoSongs(), 1);
    const before = workspace.project()!;
    workspace.editProject((project) => ({ ...project, title: "Edited", notes: "project note" }));
    expect(workspace.project()?.title).toBe("Edited");

    workspace.selectSong(2);
    workspace.history.undo();
    expect(workspace.project()).toBe(before);
    expect(workspace.activeSongId()).toBe(2);
    expect(workspace.session()?.bpm).toBe(90);
  });

  it("commits the active Session without changing inactive song state", () => {
    const workspace = createProjectWorkspace();
    workspace.resetProject(twoSongs(), 1);
    const inactive = workspace.project()!.songs[1];
    workspace.history.beginTransaction();
    workspace.history.setSession((session) => session ? { ...session, bpm: 135 } : session);

    expect(workspace.project()!.songs[0].bpm).toBe(135);
    expect(workspace.project()!.songs[1]).toBe(inactive);
    workspace.selectSong(2);
    expect(workspace.session()?.bpm).toBe(90);
  });

  it("commits shared phrase edits to project authority and refreshes placements", () => {
    const workspace = createProjectWorkspace();
    workspace.resetProject(twoSongs(), 1);
    const phraseId = workspace.session()!.patterns![0].id;
    const notes = [{ pitch: 72, start_beats: 0, length_beats: 2, velocity: 1 }];
    workspace.history.beginTransaction();
    workspace.history.setSession((session) => session ? {
      ...session,
      patterns: session.patterns!.map((phrase) => phrase.id === phraseId
        ? { ...phrase, notes, length_beats: 8 }
        : phrase),
    } : session);

    expect(workspace.project()!.patterns[0].notes).toBe(notes);
    expect(workspace.session()!.tracks[0].clips[0].notes).toBe(notes);
    expect(workspace.session()!.tracks[0].clips[0].loop_unit_beats).toBe(8);
  });

  it("marks only the captured saved project, preserving edits made during a save", () => {
    const workspace = createProjectWorkspace();
    workspace.resetProject(twoSongs(), 1);
    workspace.editProject((project) => ({ ...project, title: "Ready to save" }));
    const captured = workspace.project()!;
    workspace.editProject((project) => ({ ...project, notes: "edited while saving" }));

    workspace.markSaved(captured);
    expect(workspace.history.isDirty()).toBe(true);
    workspace.history.undo();
    expect(workspace.project()).toBe(captured);
    expect(workspace.history.isDirty()).toBe(false);
  });
});

import { describe, expect, it } from "vitest";

import { createProjectWorkspace } from "./createProjectWorkspace";
import { createSong, migrateSessionToProject } from "./projectDocument";
import { transferPlacement } from "./canvasPlacements";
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

  it("keeps per-song video in history without changing the musical projection", () => {
    const workspace = createProjectWorkspace();
    const otherVideo = { source: "documentsize 640x480\n" };
    const initial = twoSongs();
    workspace.resetProject({
      ...initial,
      songs: initial.songs.map((song) => song.id === 2 ? { ...song, video: otherVideo } : song),
    });
    const musicalSession = workspace.session();
    const video = { source: "documentsize 1280x720\ntimeline duration=4s fps=24\n", path: "/art/Opening.strok" };

    workspace.editProject((project) => ({
      ...project,
      songs: project.songs.map((song) => song.id === 1 ? { ...song, video } : song),
    }));
    expect(workspace.project()?.songs.map((song) => song.video)).toEqual([video, otherVideo]);
    expect(workspace.session()).toBe(musicalSession);
    expect(workspace.session()).not.toHaveProperty("video");
    expect(workspace.history.isDirty()).toBe(true);

    workspace.history.undo();
    expect(workspace.project()?.songs[0]).not.toHaveProperty("video");
    expect(workspace.session()).toBe(musicalSession);
    workspace.history.redo();
    expect(workspace.project()?.songs[0]?.video).toBe(video);
    expect(workspace.session()).toBe(musicalSession);

    workspace.history.setSession((session) => session && { ...session, bpm: 104 });
    expect(workspace.session()?.bpm).toBe(104);
    expect(workspace.project()?.songs[0]?.video).toBe(video);
  });

  it("undoes and redoes one cross-song occurrence move as a whole project transaction", () => {
    const workspace = createProjectWorkspace();
    workspace.resetProject(twoSongs(), 1);
    const before = workspace.project()!;
    const clip = before.songs[0]!.tracks[0]!.clips[0]!;
    workspace.editProject((project) => transferPlacement(project, { source: { kind: "song", songId: 1, trackId: 1, clipId: clip.id },
      target: { kind: "song", songId: 2, startBeats: 6, y: 40 }, mode: "move" }).project);
    expect(workspace.project()!.songs[0]!.tracks[0]!.clips).toHaveLength(0);
    expect(workspace.project()!.songs[1]?.tracks.flatMap((track) => track.clips)).toHaveLength(1);
    workspace.selectSong(2);
    workspace.history.undo();
    expect(workspace.project()).toBe(before);
    expect(workspace.activeSongId()).toBe(2);
    workspace.history.redo();
    expect(workspace.project()!.songs[0]!.tracks[0]!.clips).toHaveLength(0);
    expect(workspace.project()!.songs[1]?.tracks.flatMap((track) => track.clips)).toHaveLength(1);
  });

  it("does not coalesce rapid edits made on opposite sides of a song switch", () => {
    const workspace = createProjectWorkspace();
    workspace.resetProject(twoSongs(), 1);
    workspace.history.setSession((session) => session ? { ...session, bpm: 130 } : session);
    workspace.selectSong(2);
    workspace.history.setSession((session) => session ? { ...session, bpm: 95 } : session);

    workspace.history.undo();
    expect(workspace.project()!.songs[0]?.bpm).toBe(130);
    expect(workspace.project()!.songs[1]?.bpm).toBe(90);
    workspace.history.undo();
    expect(workspace.project()!.songs[0]?.bpm).toBe(120);
  });

  it("commits the active Session without changing inactive song state", () => {
    const workspace = createProjectWorkspace();
    workspace.resetProject(twoSongs(), 1);
    const inactive = workspace.project()!.songs[1];
    workspace.history.beginTransaction();
    workspace.history.setSession((session) => session ? { ...session, bpm: 135 } : session);

    expect(workspace.project()!.songs[0]?.bpm).toBe(135);
    expect(workspace.project()!.songs[1]).toBe(inactive);
    workspace.selectSong(2);
    expect(workspace.session()?.bpm).toBe(90);
  });

  it("commits shared phrase edits to project authority and refreshes placements", () => {
    const workspace = createProjectWorkspace();
    workspace.resetProject(twoSongs(), 1);
    const phraseId = workspace.session()!.patterns![0]!.id;
    const notes = [{ pitch: 72, start_beats: 0, length_beats: 2, velocity: 1 }];
    workspace.history.beginTransaction();
    workspace.history.setSession((session) => session ? {
      ...session,
      patterns: session.patterns!.map((phrase) => phrase.id === phraseId
        ? { ...phrase, notes, length_beats: 8 }
        : phrase),
    } : session);

    expect(workspace.project()!.patterns[0]!.notes).toBe(notes);
    expect(workspace.session()!.tracks[0]!.clips[0]!.notes).toBe(notes);
    expect(workspace.session()!.tracks[0]?.clips[0]?.loop_unit_beats).toBe(8);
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

  it("keeps a phrase that was placed in two songs apart, so an edit in one leaves the other, and saves clean", () => {
    const workspace = createProjectWorkspace();
    const project = twoSongs();
    const phrase = project.patterns[0]!;
    const withInactivePlacement: ProjectDocument = {
      ...project,
      songs: project.songs.map((song) => song.id === 2 ? {
        ...song,
        tracks: song.tracks.map((track) => ({ ...track, clips: [{
          id: 1, pattern_id: phrase.id, loop_unit_beats: phrase.length_beats,
          start_bars: 0, length_bars: 1, notes: phrase.notes,
        }] })),
      } : song),
    };
    workspace.resetProject(withInactivePlacement, 1);
    const notes = [{ pitch: 77, start_beats: 0, length_beats: 1, velocity: 1 }];
    workspace.history.beginTransaction();
    workspace.history.setSession((session) => session ? {
      ...session,
      patterns: session.patterns!.map((item) => item.id === phrase.id ? { ...item, notes } : item),
    } : session);

    const captured = workspace.project()!;
    expect(captured.songs[0]!.tracks[0]!.clips[0]!.notes).toBe(notes);
    expect(captured.songs[1]!.tracks[0]!.clips[0]!.notes).toEqual(phrase.notes);
    expect(captured.songs[1]!.tracks[0]!.clips[0]!.pattern_id).not.toBe(captured.songs[0]!.tracks[0]!.clips[0]!.pattern_id);
    workspace.markSaved(captured);
    expect(workspace.history.isDirty()).toBe(false);
  });

  it("gives a duplicated track its own sound, so changing the copy's sound leaves the original's", () => {
    const workspace = createProjectWorkspace();
    workspace.resetProject(twoSongs(), 1);
    const original = workspace.session()!.tracks[0]!;
    // What "Duplicate track" does: the copy's clips keep their phrases.
    workspace.history.setSession((session) => session && {
      ...session,
      tracks: [...session.tracks, { ...original, id: 99, name: `${original.name} copy`, clips: original.clips.map((clip) => ({ ...clip, id: clip.id + 100 })) }],
    });
    const soundOf = (trackId: number) => {
      const session = workspace.session()!;
      const phraseId = session.tracks.find((track) => track.id === trackId)!.clips[0]!.pattern_id;
      return session.patterns!.find((phrase) => phrase.id === phraseId)!.instrument_id!;
    };
    expect(soundOf(99)).not.toBe(soundOf(original.id));
    const before = workspace.session()!.instruments!.find((sound) => sound.id === soundOf(original.id))!.expression;
    workspace.history.setSession((session) => session && {
      ...session,
      instruments: session.instruments!.map((sound) => sound.id === soundOf(99) ? { ...sound, expression: "pluck(@pitch)" } : sound),
    });
    expect(workspace.session()!.instruments!.find((sound) => sound.id === soundOf(original.id))!.expression).toBe(before);
    expect(workspace.session()!.instruments!.find((sound) => sound.id === soundOf(99))!.expression).toBe("pluck(@pitch)");
  });
});

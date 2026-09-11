import { expect, it } from "vitest";
import { resolvePlaybackTarget } from "./playbackTarget";
import { createSong, migrateSessionToProject } from "./projectDocument";

it("retains an explicit phrase or inactive song regardless of the active arrangement", () => {
  let project = migrateSessionToProject({ bpm: 120, time_signature: [4, 4], tracks: [], patterns: [{ id: 7, length_beats: 4, notes: [], name: "Idea", canvas_position: { x: 0, y: 0 } }], instruments: [] });
  project = createSong(project).project;
  expect(resolvePlaybackTarget(project, 2, { kind: "phrase", id: 7 })).toEqual({ kind: "phrase", id: 7 });
  expect(resolvePlaybackTarget(project, 2, { kind: "song", id: 1 })).toEqual({ kind: "song", id: 1 });
  expect(resolvePlaybackTarget(project, 2, { kind: "phrase", id: 999 })).toEqual({ kind: "song", id: 2 });
});

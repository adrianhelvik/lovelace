// @vitest-environment jsdom
import { describe, expect, it } from "vitest";
import type { ProjectDocument } from "./types";
import { nativeFileDropDestination, staggerCanvasDestination } from "./nativeFileDrop";

const project: ProjectDocument = { schema_version: 2, next_song_id: 2, patterns: [], instruments: [], imports: [], graph_synths: [], songs: [
  { id: 1, name: "Song", canvas_position: { x: 0, y: 0 }, bpm: 100, time_signature: [4, 4], tracks: [
    { id: 5, name: "Open", instrument: "sine(@pitch)", clips: [] },
    { id: 6, name: "Locked", instrument: "sine(@pitch)", clips: [], locked: true },
  ] },
] };
const arrangement = () => {
  const element = document.createElement("div");
  element.getBoundingClientRect = () => ({ left: 100, top: 0, right: 900, bottom: 500, width: 800, height: 500, x: 100, y: 0, toJSON() {} });
  return { element, scrollLeft: 200, pixelsPerBeat: 25, beatsPerBar: 4, snapBars: .5, headerWidth: 200 };
};

describe("native file drop routing", () => {
  it("routes canvas coordinates and staggers batches", () => {
    const destination = nativeFileDropDestination({ hit: document.createElement("div"), clientX: 30, clientY: 40, project, activeSongId: 1,
      resolveCanvasPoint: () => ({ x: 300, y: 200 }) })!;
    expect(destination).toEqual({ kind: "canvas", position: { x: 300, y: 200 }, bpm: 100 });
    expect(staggerCanvasDestination(destination, 2)).toMatchObject({ position: { x: 756, y: 264 } });
  });

  it("routes a lane at the snapped pointer bar", () => {
    const hit = document.createElement("div"); hit.dataset.trackLane = "5";
    expect(nativeFileDropDestination({ hit, clientX: 350, clientY: 20, project, activeSongId: 1, arrangement: arrangement() }))
      .toEqual({ kind: "lane", songId: 1, trackId: 5, offsetBars: 2.5 });
  });

  it("routes empty arrangement space at the snapped pointer bar", () => {
    const hit = document.createElement("div"); hit.dataset.arrangementEmpty = "";
    expect(nativeFileDropDestination({ hit, clientX: 350, clientY: 20, project, activeSongId: 1, arrangement: arrangement() }))
      .toEqual({ kind: "song", songId: 1, offsetBars: 2.5 });
  });

  it("rejects locked lane targets", () => {
    const hit = document.createElement("div"); hit.dataset.trackLane = "6";
    expect(nativeFileDropDestination({ hit, clientX: 0, clientY: 0, project, activeSongId: 1 })).toBeNull();
  });

  it("routes song miniature rows and rejects its locked row", () => {
    const card = document.createElement("div"); card.dataset.songDrop = "1";
    const miniature = document.createElement("div"); miniature.dataset.songMiniature = "1";
    miniature.getBoundingClientRect = () => ({ left: 0, top: 0, right: 160, bottom: 90, width: 160, height: 90, x: 0, y: 0, toJSON() {} });
    card.append(miniature);
    expect(nativeFileDropDestination({ hit: miniature, clientX: 80, clientY: 15, project, activeSongId: null }))
      .toEqual({ kind: "lane", songId: 1, trackId: 5, offsetBars: 4 });
    expect(nativeFileDropDestination({ hit: miniature, clientX: 80, clientY: 45, project, activeSongId: null })).toBeNull();
  });
});

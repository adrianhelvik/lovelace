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

  it("routes a region by its own geometry even when a child track ID collides with the active song", () => {
    const second = { ...project.songs[0]!, id: 2, name: "Other song", tracks: [{ id: 5, name: "Other track", instrument: "sine()", clips: [] }] };
    const twoSongs = { ...project, songs: [...project.songs, second], next_song_id: 3 };
    const region = document.createElement("div"); region.dataset.songDrop = "2";
    const content = document.createElement("div"); content.dataset.songMiniature = "2";
    content.getBoundingClientRect = () => ({ left: 100, top: 200, right: 900, bottom: 440, width: 800, height: 240, x: 100, y: 200, toJSON() {} });
    const placement = document.createElement("div"); placement.dataset.trackId = "5";
    content.append(placement); region.append(content);
    expect(nativeFileDropDestination({ hit: placement, clientX: 100 + 18 + 48 * 2.3, clientY: 237, project: twoSongs, activeSongId: 1,
      arrangement: arrangement() })).toEqual({ kind: "song", songId: 2, offsetBars: 2.25, y: 37 });
    // The header has no content-space time or lane; it still targets the named song.
    expect(nativeFileDropDestination({ hit: region, clientX: 150, clientY: 180, project: twoSongs, activeSongId: 1 }))
      .toEqual({ kind: "song", songId: 2, offsetBars: 0 });
  });
});

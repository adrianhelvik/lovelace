// @vitest-environment jsdom
import { describe, expect, it } from "vitest";
import type { ProjectDocument } from "./types";
import { dropPointInPage, nativeFileDropTarget, planNativeFileDrop, staggerCanvasDestination, type CanvasPointResolver } from "./nativeFileDrop";

const project: ProjectDocument = { schema_version: 2, next_song_id: 2, patterns: [], instruments: [], imports: [], graph_synths: [], songs: [
  { id: 1, name: "Song", canvas_position: { x: 0, y: 0 }, bpm: 100, time_signature: [4, 4], tracks: [
    { id: 5, name: "Open", instrument: "sine(@pitch)", clips: [] },
    { id: 6, name: "Locked", instrument: "sine(@pitch)", clips: [], locked: true },
    { id: 7, name: "Drums", instrument: "sine(@pitch)", clips: [], is_group: true },
  ] },
] };
const arrangement = () => {
  const element = document.createElement("div");
  element.getBoundingClientRect = () => ({ left: 100, top: 0, right: 900, bottom: 500, width: 800, height: 500, x: 100, y: 0, toJSON() {} });
  return { element, scrollLeft: 200, pixelsPerBeat: 25, beatsPerBar: 4, snapBars: .5, headerWidth: 200 };
};
const chrome = () => document.createElement("div");
/** A canvas that is showing, where only points inside it resolve without clamping. */
const canvasOutsidePointer: CanvasPointResolver = (_x, _y, options) => (options?.clamp ? { x: 12, y: 34 } : null);

describe("native file drop routing", () => {
  it("routes canvas coordinates and staggers batches", () => {
    const target = nativeFileDropTarget({ hit: chrome(), clientX: 30, clientY: 40, project, activeSongId: 1,
      resolveCanvasPoint: () => ({ x: 300, y: 200 }) });
    expect(target).toEqual({ kind: "destination", destination: { kind: "canvas", position: { x: 300, y: 200 }, bpm: 100 } });
    if (target.kind !== "destination") throw new Error("expected a destination");
    expect(staggerCanvasDestination(target.destination, 2)).toMatchObject({ position: { x: 756, y: 264 } });
  });

  it("routes a lane at the snapped pointer bar", () => {
    const hit = chrome(); hit.dataset.trackLane = "5";
    expect(nativeFileDropTarget({ hit, clientX: 350, clientY: 20, project, activeSongId: 1, arrangement: arrangement() }))
      .toEqual({ kind: "destination", destination: { kind: "lane", songId: 1, trackId: 5, offsetBars: 2.5 } });
  });

  it("routes empty arrangement space at the snapped pointer bar", () => {
    const hit = chrome(); hit.dataset.arrangementEmpty = "";
    expect(nativeFileDropTarget({ hit, clientX: 350, clientY: 20, project, activeSongId: 1, arrangement: arrangement() }))
      .toEqual({ kind: "destination", destination: { kind: "song", songId: 1, offsetBars: 2.5 } });
  });

  it("refuses a locked track and a group track and says why", () => {
    const locked = chrome(); locked.dataset.trackLane = "6";
    expect(nativeFileDropTarget({ hit: locked, clientX: 0, clientY: 0, project, activeSongId: 1, resolveCanvasPoint: canvasOutsidePointer }))
      .toEqual({ kind: "refused", reason: 'The track "Locked" is locked. Unlock it to drop files on it.' });
    const group = chrome(); group.dataset.trackLane = "7";
    expect(nativeFileDropTarget({ hit: group, clientX: 0, clientY: 0, project, activeSongId: 1, resolveCanvasPoint: canvasOutsidePointer }))
      .toEqual({ kind: "refused", reason: '"Drums" is a group track. Drop the file on a track inside it.' });
  });

  it("routes a region by its own geometry even when a child track ID collides with the active song", () => {
    const second = { ...project.songs[0]!, id: 2, name: "Other song", tracks: [{ id: 5, name: "Other track", instrument: "sine()", clips: [] }] };
    const twoSongs = { ...project, songs: [...project.songs, second], next_song_id: 3 };
    const region = chrome(); region.dataset.songDrop = "2";
    const content = chrome(); content.dataset.songMiniature = "2";
    content.getBoundingClientRect = () => ({ left: 100, top: 200, right: 900, bottom: 440, width: 800, height: 240, x: 100, y: 200, toJSON() {} });
    const placement = chrome(); placement.dataset.trackId = "5";
    content.append(placement); region.append(content);
    expect(nativeFileDropTarget({ hit: placement, clientX: 100 + 18 + 48 * 2.3, clientY: 237, project: twoSongs, activeSongId: 1,
      arrangement: arrangement() })).toEqual({ kind: "destination", destination: { kind: "song", songId: 2, offsetBars: 2, y: 37 } });
    // The header has no content-space time or lane. It still targets the named song.
    expect(nativeFileDropTarget({ hit: region, clientX: 150, clientY: 180, project: twoSongs, activeSongId: 1 }))
      .toEqual({ kind: "destination", destination: { kind: "song", songId: 2, offsetBars: 0 } });
  });

  it("puts a drop on the canvas card of a song that has no sound yet into that song", () => {
    const card = chrome(); card.dataset.songDrop = "1";
    const message = chrome(); message.textContent = "Start with a sound";
    card.append(message);
    expect(nativeFileDropTarget({ hit: message, clientX: 300, clientY: 200, project, activeSongId: null, resolveCanvasPoint: () => ({ x: 1, y: 2 }) }))
      .toEqual({ kind: "destination", destination: { kind: "song", songId: 1, offsetBars: 0 } });
  });

  it("falls back to the canvas point nearest the pointer when the drop is over other parts of the window", () => {
    expect(nativeFileDropTarget({ hit: chrome(), clientX: 5, clientY: 5, project, activeSongId: 1, resolveCanvasPoint: canvasOutsidePointer }))
      .toEqual({ kind: "destination", destination: { kind: "canvas", position: { x: 12, y: 34 }, bpm: 100 } });
    expect(nativeFileDropTarget({ hit: null, clientX: 5, clientY: 5, project, activeSongId: null, resolveCanvasPoint: canvasOutsidePointer }))
      .toEqual({ kind: "destination", destination: { kind: "canvas", position: { x: 12, y: 34 }, bpm: 120 } });
  });

  it("falls back to the active song at bar 0 when no canvas is showing", () => {
    expect(nativeFileDropTarget({ hit: chrome(), clientX: 5, clientY: 5, project, activeSongId: 1, resolveCanvasPoint: () => null }))
      .toEqual({ kind: "destination", destination: { kind: "song", songId: 1, offsetBars: 0 } });
  });

  it("finds nowhere only without a canvas and without an active song", () => {
    expect(nativeFileDropTarget({ hit: chrome(), clientX: 5, clientY: 5, project, activeSongId: null, resolveCanvasPoint: () => null }))
      .toEqual({ kind: "nowhere" });
  });
});

describe("native file drop position", () => {
  it("keeps the CSS pixels that macOS and Linux report", () => {
    expect(dropPointInPage({ x: 800, y: 500 }, { windows: false, devicePixelRatio: 2 })).toEqual({ x: 800, y: 500 });
  });

  it("turns the physical pixels that Windows reports into CSS pixels", () => {
    expect(dropPointInPage({ x: 1200, y: 750 }, { windows: true, devicePixelRatio: 1.5 })).toEqual({ x: 800, y: 500 });
  });
});

describe("native file drop plan", () => {
  const onCanvas = { kind: "destination" as const, destination: { kind: "canvas" as const, position: { x: 0, y: 0 }, bpm: 120 } };

  it("imports MIDI, WAV, MP3, FLAC and AIFF files, in any letter case", () => {
    const paths = ["/takes/lead.mp3", "/takes/Pad.MP3", "/takes/drums.wav", "/takes/bass.mid", "/takes/keys.MIDI",
      "/takes/room.aiff", "/takes/old.FLAC", "/takes/hit.aif"];
    expect(planNativeFileDrop(paths, onCanvas)).toEqual({ files: paths, destination: onCanvas.destination, warning: null });
  });

  it("names a dropped file it cannot import", () => {
    expect(planNativeFileDrop(["/notes/todo.txt"], onCanvas))
      .toEqual({ files: [], destination: null, warning: 'Cannot import "todo.txt". Only MIDI and audio files (WAV, MP3, FLAC, AIFF) can be dropped.' });
  });

  it("imports the files it can and names the ones it skips", () => {
    expect(planNativeFileDrop(["/takes/room.ogg", "/takes/lead.wav", "C:\\notes\\todo.txt", "/takes/._lead.wav"], onCanvas)).toEqual({
      files: ["/takes/lead.wav"],
      destination: onCanvas.destination,
      warning: 'Cannot import "room.ogg", "todo.txt" and "._lead.wav". Only MIDI and audio files (WAV, MP3, FLAC, AIFF) can be dropped.',
    });
  });

  it("imports nothing and says why when the place under the pointer refuses the drop", () => {
    expect(planNativeFileDrop(["/takes/lead.wav"], { kind: "refused", reason: 'The track "Locked" is locked. Unlock it to drop files on it.' }))
      .toEqual({ files: [], destination: null, warning: 'The track "Locked" is locked. Unlock it to drop files on it.' });
  });

  it("asks for a canvas or a song only when there is nowhere to put the file", () => {
    expect(planNativeFileDrop(["/takes/lead.mp3"], { kind: "nowhere" }))
      .toEqual({ files: [], destination: null, warning: "To import MIDI or audio files, drop them on the canvas, a song or a track." });
  });
});

import { describe, expect, it } from "vitest";
import { clipLaneMoves, clipMoveCommits, clipMoveMagnets, isCopyDrag, laneAtY, nudgeLaneMoves, resizeNoteClipsRight, resizedClipLength, trimmedClipStart, type LaneBox } from "./clipDrag";
import { MIN_CLIP_BARS } from "./snap";
import type { Session } from "./types";

const keys = (held: Partial<{ altKey: boolean; metaKey: boolean; ctrlKey: boolean }>) =>
  ({ altKey: false, metaKey: false, ctrlKey: false, ...held });

describe("isCopyDrag", () => {
  it("copies with Cmd on a Mac", () => {
    expect(isCopyDrag(keys({ metaKey: true }), true)).toBe(true);
    expect(isCopyDrag(keys({ ctrlKey: true }), true)).toBe(false);
  });

  it("copies with Ctrl elsewhere", () => {
    expect(isCopyDrag(keys({ ctrlKey: true }), false)).toBe(true);
    expect(isCopyDrag(keys({ metaKey: true }), false)).toBe(false);
  });

  it("leaves Alt to ignore snap", () => {
    expect(isCopyDrag(keys({ altKey: true }), true)).toBe(false);
    expect(isCopyDrag(keys({ altKey: true }), false)).toBe(false);
  });
});

describe("clipMoveCommits", () => {
  it("commits nothing when the clips did not move", () => {
    expect(clipMoveCommits(0, false)).toBe(false);
    expect(clipMoveCommits(1e-12, false)).toBe(false);
  });

  it("commits a move in time or to another track", () => {
    expect(clipMoveCommits(0.25, false)).toBe(true);
    expect(clipMoveCommits(0, true)).toBe(true);
  });
});

describe("resizedClipLength", () => {
  it("snaps the end of the clip to the grid, not its length", () => {
    // Start is off the grid at 0.1. The end lands on bar 1.
    expect(resizedClipLength({ startBars: 0.1, rawEndBars: 1.02, snapBars: 0.25, free: false })).toBeCloseTo(0.9);
  });

  it("does not snap while Alt is held", () => {
    expect(resizedClipLength({ startBars: 0.1, rawEndBars: 1.02, snapBars: 0.25, free: true })).toBeCloseTo(0.92);
  });

  it("keeps the clip at least one sixteenth of a bar long", () => {
    expect(resizedClipLength({ startBars: 2, rawEndBars: 1, snapBars: 0.25, free: false })).toBe(0.0625);
  });

  it("stops an audio clip at the end of its source", () => {
    expect(resizedClipLength({ startBars: 0, rawEndBars: 3, snapBars: 0.25, free: false, maxBars: 2 })).toBe(2);
  });
});

// Rows as the arrangement draws them: a collapsed row (28px), a resized row
// (200px), a folder header with no lane (40px), then a default row (88px).
const lanes: LaneBox[] = [
  { trackId: 10, top: 0, bottom: 28 },
  { trackId: 11, top: 28, bottom: 228 },
  { trackId: 13, top: 268, bottom: 356 },
];

describe("laneAtY", () => {
  it("finds the lane under the pointer whatever the row heights", () => {
    expect(laneAtY(lanes, 10)?.trackId).toBe(10);
    expect(laneAtY(lanes, 200)?.trackId).toBe(11);
    expect(laneAtY(lanes, 300)?.trackId).toBe(13);
  });

  it("picks the nearest lane when the pointer is between lanes or outside them", () => {
    expect(laneAtY(lanes, 240)?.trackId).toBe(11);
    expect(laneAtY(lanes, 260)?.trackId).toBe(13);
    expect(laneAtY(lanes, -50)?.trackId).toBe(10);
    expect(laneAtY(lanes, 900)?.trackId).toBe(13);
  });

  it("finds nothing without lanes", () => {
    expect(laneAtY([], 10)).toBeNull();
  });
});

describe("clipLaneMoves", () => {
  const anyTrack = () => true;

  it("moves the anchor's track to the lane under the pointer, with the lane's real offset", () => {
    const moves = clipLaneMoves(lanes, 10, 13, [10], anyTrack);
    expect(moves.get(10)).toEqual({ trackId: 13, offsetPx: 268 });
  });

  it("moves other selected clips by the same number of visible lanes", () => {
    const moves = clipLaneMoves(lanes, 10, 11, [10, 11], anyTrack);
    expect(moves.get(10)).toEqual({ trackId: 11, offsetPx: 28 });
    expect(moves.get(11)).toEqual({ trackId: 13, offsetPx: 240 });
  });

  it("keeps a clip on its track when its destination is off the end or refuses clips", () => {
    const moves = clipLaneMoves(lanes, 11, 13, [11, 13], (id) => id !== 13);
    expect(moves.get(11)).toEqual({ trackId: 11, offsetPx: 0 });
    expect(moves.get(13)).toEqual({ trackId: 13, offsetPx: 0 });
  });

  it("keeps clips in place when the pointer stays on the anchor's lane", () => {
    const moves = clipLaneMoves(lanes, 11, 11, [11], anyTrack);
    expect(moves.get(11)).toEqual({ trackId: 11, offsetPx: 0 });
  });
});

describe("resizeNoteClipsRight", () => {
  const session = (): Session => ({
    bpm: 120,
    time_signature: [4, 4],
    tracks: [{ id: 1, name: "Piano 1", instrument: "sine(@pitch)", clips: [
      { id: 1, start_bars: 0, length_bars: 2, notes: [] },
      { id: 2, start_bars: 4, length_bars: 1, notes: [] },
    ] }],
  });
  const lengths = (s: Session) => s.tracks[0]!.clips.map((c) => c.length_bars);

  it("commits the shortest length the resize preview shows", () => {
    expect(lengths(resizeNoteClipsRight(session(), 1, MIN_CLIP_BARS, new Set()))).toEqual([MIN_CLIP_BARS, 1]);
  });

  it("keeps every clip of a group resize at least that long", () => {
    expect(lengths(resizeNoteClipsRight(session(), 1, 0.5, new Set([1, 2])))).toEqual([0.5, MIN_CLIP_BARS]);
  });
});

describe("nudgeLaneMoves", () => {
  const anyTrack = () => true;

  it("moves clips to the next lane on screen, not the next track in the list", () => {
    // Track 12 is hidden (a folder or a hidden muted track), so it has no lane.
    const moves = nudgeLaneMoves(lanes, [11], 1, anyTrack);
    expect(moves.get(11)).toEqual({ trackId: 13, offsetPx: 240 });
  });

  it("keeps the whole group inside the lanes on screen", () => {
    const moves = nudgeLaneMoves(lanes, [11, 13], 1, anyTrack);
    expect(moves.get(11)).toEqual({ trackId: 11, offsetPx: 0 });
    expect(moves.get(13)).toEqual({ trackId: 13, offsetPx: 0 });
  });

  it("moves up by visible lanes too", () => {
    const moves = nudgeLaneMoves(lanes, [13], -1, anyTrack);
    expect(moves.get(13)?.trackId).toBe(11);
  });

  it("keeps a clip on its track when the lane below refuses clips", () => {
    const moves = nudgeLaneMoves(lanes, [11], 1, (id) => id !== 13);
    expect(moves.get(11)).toEqual({ trackId: 11, offsetPx: 0 });
  });
});

describe("clipMoveMagnets", () => {
  const session: Session = {
    bpm: 120,
    time_signature: [4, 4],
    markers: [{ id: 1, bar: 8, name: "Chorus" }],
    tracks: [{ id: 1, name: "Piano 1", instrument: "sine(@pitch)", clips: [
      { id: 1, start_bars: 0, length_bars: 2, notes: [] },
      { id: 2, start_bars: 4, length_bars: 1, notes: [] },
    ] }],
  };

  it("pulls a moved clip to song start, the edges of other clips and markers", () => {
    expect(clipMoveMagnets(session, new Set([1])).sort((a, b) => a - b)).toEqual([0, 4, 5, 8]);
  });
});

describe("trimmedClipStart", () => {
  const trim = (rawStartBars: number, extra: { free?: boolean; minStartBars?: number } = {}) =>
    trimmedClipStart({ rawStartBars, endBars: 4, snapBars: 0.25, free: false, ...extra });

  it("snaps the start to the grid", () => {
    expect(trim(1.1)).toBe(1);
  });

  it("does not snap while Alt is held", () => {
    expect(trim(1.1, { free: true })).toBeCloseTo(1.1);
  });

  it("keeps the clip at least one sixteenth of a bar long", () => {
    expect(trim(5)).toBe(4 - MIN_CLIP_BARS);
  });

  it("stops an audio clip at the start of its source", () => {
    expect(trim(0.5, { minStartBars: 1.3 })).toBe(1.3);
    expect(trim(-2)).toBe(0);
  });
});

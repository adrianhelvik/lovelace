import { describe, expect, it } from "vitest";
import type { Note } from "./types";
import {
  DEFAULT_VELOCITY,
  beatToCellIdx,
  cellKey,
  cellStartBeats,
  cellUnderPointer,
  drawnNoteLength,
  clampShiftToLatest,
  fallbackNoteLength,
  inheritedNoteLength,
  inheritedNoteVelocity,
  latestNoteStart,
  noteIndicesAtCell,
  splitBySpan,
  stampNoteInCell,
} from "./noteEntry";

const note = (pitch: number, start: number, len = 0.25, vel = 0.8): Note => ({
  pitch,
  start_beats: start,
  length_beats: len,
  velocity: vel,
});

describe("fallbackNoteLength", () => {
  it("maps the grid denominator to one musical cell", () => {
    expect(fallbackNoteLength(1)).toBe(1); // 1/4 grid → quarter
    expect(fallbackNoteLength(4)).toBe(0.25); // 1/16 grid → 1/16
    expect(fallbackNoteLength(8)).toBe(0.125); // 1/32 grid
  });
  it("never divides by zero", () => {
    expect(fallbackNoteLength(0)).toBe(1);
  });
});

describe("inheritedNoteLength", () => {
  it("prefers the last drawn length when present", () => {
    expect(inheritedNoteLength(0.5, 4)).toBe(0.5);
  });
  it("falls back to the grid cell when nothing drawn yet", () => {
    expect(inheritedNoteLength(null, 4)).toBe(0.25);
  });
  it("ignores a non-positive last length", () => {
    expect(inheritedNoteLength(0, 4)).toBe(0.25);
    expect(inheritedNoteLength(-1, 2)).toBe(0.5);
  });
});

describe("inheritedNoteVelocity", () => {
  it("prefers the last velocity", () => {
    expect(inheritedNoteVelocity(0.3)).toBe(0.3);
    expect(inheritedNoteVelocity(0.05)).toBe(0.05);
    expect(inheritedNoteVelocity(1)).toBe(1);
  });
  it("does not hand a silent velocity on to new notes", () => {
    expect(inheritedNoteVelocity(0)).toBe(DEFAULT_VELOCITY);
    expect(inheritedNoteVelocity(0.01)).toBe(DEFAULT_VELOCITY);
  });
  it("defaults when nothing set or out of range", () => {
    expect(inheritedNoteVelocity(null)).toBe(DEFAULT_VELOCITY);
    expect(inheritedNoteVelocity(1.5)).toBe(DEFAULT_VELOCITY);
    expect(inheritedNoteVelocity(-0.2)).toBe(DEFAULT_VELOCITY);
  });
});

describe("cell math", () => {
  it("rounds a beat to the nearest cell and back to its left edge", () => {
    expect(beatToCellIdx(0.24, 4)).toBe(1);
    expect(beatToCellIdx(0.26, 4)).toBe(1);
    expect(beatToCellIdx(0.5, 4)).toBe(2);
    expect(cellStartBeats(2, 4)).toBe(0.5);
  });
  it("puts a pointer in the cell it is over, also in the right half of the cell", () => {
    expect(cellUnderPointer(0.24, 4)).toBe(0);
    expect(cellUnderPointer(0.2, 4)).toBe(0);
    expect(cellUnderPointer(1.6, 1)).toBe(1);
    expect(cellUnderPointer(0.5, 4)).toBe(2);
  });
  it("keeps a pointer on a cell's left line in that cell despite float error", () => {
    expect(cellUnderPointer(0.3 / 0.1 / 10, 10)).toBe(3);
    expect(cellUnderPointer(1 / 3, 3)).toBe(1);
  });
  it("keys are distinct per pitch and cell", () => {
    expect(cellKey(60, 3)).toBe("60:3");
    expect(cellKey(60, 3)).not.toBe(cellKey(61, 3));
  });
});

describe("noteIndicesAtCell", () => {
  const notes = [note(60, 0), note(60, 0.25), note(62, 0.25)];
  it("finds a note whose start matches the cell's left edge", () => {
    expect(noteIndicesAtCell(notes, 60, 1, 4)).toEqual([1]); // cell 1 = beat 0.25
    expect(noteIndicesAtCell(notes, 62, 1, 4)).toEqual([2]);
  });
  it("is empty when the cell is free", () => {
    expect(noteIndicesAtCell(notes, 64, 1, 4)).toEqual([]);
    expect(noteIndicesAtCell(notes, 60, 3, 4)).toEqual([]);
  });
});

describe("stampNoteInCell (paint run)", () => {
  it("appends a note of the inherited length at the cell's left edge", () => {
    const { notes, added } = stampNoteInCell([], 60, 4, 4, 0.25, 0.8);
    expect(added).toBe(true);
    expect(notes).toEqual([{ pitch: 60, start_beats: 1, length_beats: 0.25, velocity: 0.8 }]);
  });
  it("refuses to stack a second note in an occupied cell", () => {
    const existing = [note(60, 0.25)];
    const { notes, added } = stampNoteInCell(existing, 60, 1, 4, 0.25, 0.8);
    expect(added).toBe(false);
    expect(notes).toHaveLength(1);
  });
  it("paints a 16-step line across cells at the inherited length", () => {
    // Drag straight across sixteen 1/16 cells on one pitch.
    let notes: Note[] = [];
    for (let cell = 0; cell < 16; cell++) {
      const r = stampNoteInCell(notes, 60, cell, 4, 0.25, 0.9);
      expect(r.added).toBe(true);
      notes = r.notes;
    }
    expect(notes).toHaveLength(16);
    expect(notes[0]!.start_beats).toBe(0);
    expect(notes[15]!.start_beats).toBeCloseTo(3.75);
    expect(notes.every((n) => n.length_beats === 0.25 && n.velocity === 0.9)).toBe(true);
  });
});

describe("keeping notes inside the clip", () => {
  it("allows a start up to the last grid cell", () => {
    expect(latestNoteStart(4, 4)).toBe(3.75);
    expect(latestNoteStart(4, 1)).toBe(3);
    expect(latestNoteStart(0.1, 1)).toBe(0);
  });

  it("stops a rightward shift when the latest note reaches the last cell", () => {
    expect(clampShiftToLatest([1, 3], 5, 3.75)).toBe(0.75);
    expect(clampShiftToLatest([1, 3], 0.5, 3.75)).toBe(0.5);
  });

  it("passes a leftward shift through", () => {
    expect(clampShiftToLatest([1, 3], -2, 3.75)).toBe(-2);
  });

  it("keeps notes already past the last cell from moving further right", () => {
    expect(clampShiftToLatest([3.9], 1, 3.75)).toBe(0);
  });

  it("splits notes into those that start inside the span and those that do not", () => {
    const { inside, outside } = splitBySpan([note(60, 0), note(62, 3.75), note(64, 4), note(65, 5)], 4);
    expect(inside.map((n) => n.pitch)).toEqual([60, 62]);
    expect(outside).toBe(2);
  });
});

describe("drawnNoteLength", () => {
  it("covers the pressed cell, the cell under the pointer and every cell between", () => {
    expect(drawnNoteLength(4, 7, 4, 8)).toBe(1);
    expect(drawnNoteLength(4, 4, 4, 8)).toBe(0.25);
  });
  it("gives one cell when the pointer is left of the pressed cell", () => {
    expect(drawnNoteLength(4, 1, 4, 8)).toBe(0.25);
  });
  it("ends the note at the span end", () => {
    expect(drawnNoteLength(12, 40, 4, 4)).toBe(1);
  });
});

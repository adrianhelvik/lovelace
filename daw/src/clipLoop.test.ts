import { describe, expect, it } from "vitest";
import { loopBoundaries, loopPeriodBeats, tileLoopedNotes } from "./clipLoop";
import type { Note } from "./types";

const note = (start_beats: number, length_beats = 1): Note => ({ pitch: 60, start_beats, length_beats, velocity: 0.8 });

describe("loopPeriodBeats", () => {
  it("is the phrase length a linked clip carries", () => {
    expect(loopPeriodBeats({ loop: true, loop_unit_beats: 16 }, [note(0)], 4)).toBe(16);
  });

  it("is the whole bars that hold the notes when the clip carries no length", () => {
    expect(loopPeriodBeats({ loop: true }, [note(0), note(4.5)], 4)).toBe(8);
  });

  it("is null for a clip that does not loop, and for one without notes", () => {
    expect(loopPeriodBeats({ loop: false, loop_unit_beats: 4 }, [note(0)], 4)).toBeNull();
    expect(loopPeriodBeats({ loop: true, loop_unit_beats: 4 }, [], 4)).toBeNull();
  });
});

describe("tileLoopedNotes", () => {
  it("copies the notes once per pass and marks every copy after the first", () => {
    const tiled = tileLoopedNotes([note(0), note(2)], 4, 12);
    expect(tiled.map((n) => n.start_beats)).toEqual([0, 2, 4, 6, 8, 10]);
    expect(tiled.map((n) => n.repeat)).toEqual([false, false, true, true, true, true]);
  });

  it("cuts the last pass at the end of the clip", () => {
    const tiled = tileLoopedNotes([note(0, 3)], 4, 6);
    expect(tiled.map((n) => [n.start_beats, n.length_beats])).toEqual([[0, 3], [4, 2]]);
  });

  it("leaves the notes as they are when the clip plays them once", () => {
    expect(tileLoopedNotes([note(1)], null, 8)).toEqual([{ ...note(1), repeat: false }]);
    expect(tileLoopedNotes([note(1)], 8, 8)).toEqual([{ ...note(1), repeat: false }]);
  });
});

describe("loopBoundaries", () => {
  it("lists where each new pass starts inside the clip", () => {
    expect(loopBoundaries(4, 16)).toEqual([4, 8, 12]);
    expect(loopBoundaries(4, 4)).toEqual([]);
    expect(loopBoundaries(null, 16)).toEqual([]);
  });
});

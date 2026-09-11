import { describe, expect, it } from "vitest";

import { applyNoteGesture, gestureClickTargets, gestureDropTargets } from "./noteGesture";
import type { Note } from "./types";

const source: Note = {
  pitch: 62,
  start_beats: 1.25,
  length_beats: 1.5,
  velocity: 0.72,
  attributes: { pan: -0.25 },
  expression: {
    bend: { from: -2, to: 3, curve: "ease_out" },
    tremolo: { rate: { kind: "hz", value: 4 }, depth: { from: 0.1, to: 0.4, curve: "linear" } },
  },
};

describe("note gesture helpers", () => {
  it("adds each gesture without discarding the note's musical data or other expressions", () => {
    const vibrato = applyNoteGesture(source, "vibrato");
    expect(vibrato).toMatchObject({
      pitch: 62, start_beats: 1.25, length_beats: 1.5, velocity: 0.72,
      attributes: { pan: -0.25 }, expression: { bend: source.expression!.bend, tremolo: source.expression!.tremolo },
    });
    expect(vibrato.expression?.vibrato?.depth.to).toBe(30);

    const rise = applyNoteGesture(source, "rise");
    expect(rise.expression?.bend).toEqual({ from: 0, to: 7, curve: "ease_in" });
    expect(rise.expression?.tremolo).toEqual(source.expression!.tremolo);
    expect(applyNoteGesture(source, "fall").expression?.bend?.to).toBe(-7);
    expect(applyNoteGesture(source, "tremolo").expression?.tremolo?.depth.to).toBe(0.65);
  });

  it("uses the selected group only when the drop lands in it", () => {
    const selection = new Set([0, 2]);
    expect([...gestureDropTargets(selection, 2)]).toEqual([0, 2]);
    expect([...gestureDropTargets(selection, 1)]).toEqual([1]);
    expect([...gestureClickTargets(selection, 3)]).toEqual([0, 2]);
    expect([...gestureClickTargets(new Set(), 3)]).toEqual([0, 1, 2]);
  });
});

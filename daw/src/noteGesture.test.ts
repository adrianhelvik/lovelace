import { describe, expect, it } from "vitest";

import {
  addNoteGesture,
  allHaveNoteGesture,
  applyNoteGesture,
  gestureClickTargets,
  gestureDropTargets,
  hasNoteGesture,
  toggleNoteGesture,
} from "./noteGesture";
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

  it("adds an effect only where it is missing and keeps tuned values", () => {
    const tuned = { rate: { kind: "hz" as const, value: 5.7 }, depth: { from: 3, to: 42, curve: "linear" as const } };
    const notes: Note[] = [
      { pitch: 60, start_beats: 0, length_beats: 1, velocity: 0.8, expression: { vibrato: tuned } },
      { pitch: 62, start_beats: 1, length_beats: 1, velocity: 0.8 },
      { pitch: 64, start_beats: 2, length_beats: 1, velocity: 0.8 },
    ];
    const next = toggleNoteGesture(notes, new Set([0, 1]), "vibrato");
    expect(next[0]).toBe(notes[0]);
    expect(next[1]?.expression?.vibrato?.depth.to).toBe(30);
    expect(next[2]).toBe(notes[2]);
  });

  it("removes an effect when every target already has it", () => {
    const notes = [applyNoteGesture(source, "vibrato"), applyNoteGesture({ ...source, pitch: 64 }, "vibrato")];
    expect(allHaveNoteGesture(notes, new Set([0, 1]), "vibrato")).toBe(true);
    const next = toggleNoteGesture(notes, new Set([0, 1]), "vibrato");
    expect(next.map((note) => note.expression?.vibrato)).toEqual([undefined, undefined]);
    expect(next[0]?.expression?.bend).toEqual(source.expression!.bend);
  });

  it("tells a rise from a fall by the bend direction", () => {
    const rising = applyNoteGesture(source, "rise");
    expect(hasNoteGesture(rising, "rise")).toBe(true);
    expect(hasNoteGesture(rising, "fall")).toBe(false);
    // The source bends from −2 to +3, a rise. A Fall click replaces it.
    expect(toggleNoteGesture([source], new Set([0]), "fall")[0]?.expression?.bend?.to).toBe(-7);
    expect(addNoteGesture(source, "rise")).toBe(source);
    expect(toggleNoteGesture([source], new Set([0]), "rise")[0]?.expression?.bend).toBeUndefined();
  });

  it("uses the selected group only when the drop lands in it", () => {
    const selection = new Set([0, 2]);
    expect([...gestureDropTargets(selection, 2)]).toEqual([0, 2]);
    expect([...gestureDropTargets(selection, 1)]).toEqual([1]);
    expect([...gestureClickTargets(selection, 3)]).toEqual([0, 2]);
    expect([...gestureClickTargets(new Set(), 3)]).toEqual([0, 1, 2]);
  });
});

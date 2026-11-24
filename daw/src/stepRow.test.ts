import { describe, expect, it } from "vitest";
import { fitsStepRow, fitsStepRows, setStepVelocity, stepRowsOf, stepsOf, toggleStep } from "./stepRow";

const hit = (pitch: number, start: number) => ({ pitch, start_beats: start, length_beats: 0.25, velocity: 0.8 });
const kick = { kind: "drum hit" as const, name: "Synth Kick", pitch: 36 };

describe("stepsOf", () => {
  it("makes one step per grid cell and marks the steps with a hit", () => {
    const steps = stepsOf([hit(36, 1), hit(38, 2)], 36, 4, 4);
    expect(steps).toHaveLength(16);
    expect(steps.filter((s) => s.on).map((s) => s.index)).toEqual([4]);
  });
});

describe("toggleStep", () => {
  it("never adds a silent hit", () => {
    expect(toggleStep([], 36, 0, 4, 0)[0]!.velocity).toBe(0.01);
    expect(toggleStep([], 36, 0, 4, 1.5)[0]!.velocity).toBe(1);
  });
  it("adds a one-step hit to an empty step and removes it again", () => {
    const on = toggleStep([], 36, 6, 4, 0.7);
    expect(on).toEqual([{ pitch: 36, start_beats: 1.5, length_beats: 0.25, velocity: 0.7 }]);
    expect(toggleStep(on, 36, 6, 4, 0.7)).toEqual([]);
  });

  it("leaves hits on other rows alone", () => {
    expect(toggleStep([hit(38, 1.5)], 36, 6, 4, 0.8)).toHaveLength(2);
  });
});

describe("fitsStepRow", () => {
  it("fits a drum whose notes are all on its row", () => {
    expect(fitsStepRow(kick, [])).toBe(true);
    expect(fitsStepRow(kick, [hit(36, 0)])).toBe(true);
  });
  it("does not fit a drum with a note on another row, or a pitched sound", () => {
    expect(fitsStepRow(kick, [hit(36, 0), hit(60, 1)])).toBe(false);
    expect(fitsStepRow({ kind: "notes", low: 24, high: 48 }, [])).toBe(false);
  });
});

describe("a kit's step rows", () => {
  const kit = { kind: "kit" as const, pads: [{ pitch: 36, name: "Kick" }, { pitch: 42, name: "Closed hat" }] };

  it("shows one row per pad", () => {
    expect(stepRowsOf(kit)).toEqual(kit.pads);
    expect(stepRowsOf({ kind: "kit" })).toBeNull();
    expect(stepRowsOf(kick)).toEqual([{ pitch: 36, name: "Synth Kick" }]);
  });

  it("fits a phrase whose notes are all on the pads' rows", () => {
    expect(fitsStepRows(kit, [hit(36, 0), hit(42, 0.5)])).toBe(true);
    expect(fitsStepRows(kit, [hit(36, 0), hit(38, 1)])).toBe(false);
  });

  it("toggles a hit on the pad's own pitch", () => {
    const on = toggleStep([hit(36, 0)], 42, 2, 4, 0.8);
    expect(on.map((n) => [n.pitch, n.start_beats])).toEqual([[36, 0], [42, 0.5]]);
  });
});

describe("setStepVelocity", () => {
  it("changes the velocity of the step's hit and no other", () => {
    const notes = [hit(36, 0), hit(36, 0.25), hit(42, 0)];
    const next = setStepVelocity(notes, 36, 1, 4, 0.3);
    expect(next.map((n) => n.velocity)).toEqual([0.8, 0.3, 0.8]);
    expect(stepsOf(next, 36, 1, 4).map((s) => s.velocity)).toEqual([0.8, 0.3, 0, 0]);
  });
});

describe("the width of step cells", async () => {
  const { stepRowPixelsPerBeat, LARGEST_STEP_CELL } = await import("./stepRow");
  it("uses the width there is for a one-bar phrase, up to the largest cell", () => {
    // 16 steps in a 988 px wide area: 61 px each would be too wide.
    expect(stepRowPixelsPerBeat(988, 4, 4, 64) / 4).toBe(LARGEST_STEP_CELL);
    // 32 steps in the same area fit at about 31 px each.
    expect(stepRowPixelsPerBeat(988, 8, 4, 64) / 4).toBeCloseTo(988 / 32);
  });
  it("keeps a closer zoom", () => {
    expect(stepRowPixelsPerBeat(988, 4, 4, 400)).toBe(400);
  });
  it("keeps the zoom before the width is known", () => {
    expect(stepRowPixelsPerBeat(0, 4, 4, 64)).toBe(64);
  });
});

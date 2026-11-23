import { describe, expect, it } from "vitest";
import { loopAfterMeterChange, loopFromTypedBars, loopLabel } from "./loopBars";
import { loopBarsBetween } from "./rulerGesture";

describe("a loop in bars", () => {
  it("loops bars 5 to 8 for a drag from near the start of bar 5 to the end of bar 8, a little past the line", () => {
    expect(loopBarsBetween(4.2, 8.05)).toEqual([4, 8]);
    expect(loopBarsBetween(4.2, 7.95)).toEqual([4, 8]);
  });

  it("starts at the grid line nearest the press, not the one before it", () => {
    expect(loopBarsBetween(4.6, 8.05)).toEqual([5, 8]);
    expect(loopBarsBetween(4.6, 7.9, 0.25)).toEqual([4.5, 8]);
    expect(loopBarsBetween(4.65, 7.9, 0.25)).toEqual([4.75, 8]);
  });

  it("selects the same bars when dragged right to left", () => {
    expect(loopBarsBetween(7.9, 4.2)).toEqual([4, 8]);
  });

  it("selects one grid step for a short drag", () => {
    expect(loopBarsBetween(4.2, 4.4)).toEqual([4, 5]);
    expect(loopBarsBetween(4.2, 4.3, 0.25)).toEqual([4.25, 4.5]);
  });

  it("leaves the ends where they are with snapping off", () => {
    expect(loopBarsBetween(4.3, 6.7, 0)).toEqual([4.3, 6.7]);
  });

  it("says the loop as bars, with beats only off the bar grid", () => {
    expect(loopLabel([16, 32], 4)).toBe("bars 5–8");
    expect(loopLabel([16, 20], 4)).toBe("bar 5");
    expect(loopLabel([18, 29], 4)).toBe("from 5.3 to 8.2");
  });

  it("reads a typed start bar and end bar, both counted from 1", () => {
    expect(loopFromTypedBars("5", "8", 4)).toEqual({ loop: [16, 32] });
    expect(loopFromTypedBars("5", "5", 3)).toEqual({ loop: [12, 15] });
    expect(loopFromTypedBars("8", "5", 4)).toEqual({ error: "The end bar comes before the start bar." });
    expect(loopFromTypedBars("x", "5", 4)).toEqual({ error: "Type a bar number, like 5." });
  });

  it("keeps its bars when the time signature changes", () => {
    expect(loopAfterMeterChange([16, 32], 4, 3)).toEqual([12, 24]);
    // Off the bar grid, the loop keeps its bar and beat.
    expect(loopAfterMeterChange([18, 29], 4, 3)).toEqual([14, 22]);
  });
});

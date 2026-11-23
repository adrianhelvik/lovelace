import { describe, expect, it } from "vitest";
import { loopBarsBetween, rulerRelease } from "./rulerGesture";

describe("a press on a ruler", () => {
  it("seeks where it was pressed when it does not move", () => {
    expect(rulerRelease(4.3, 4.32, 1)).toEqual({ kind: "seek", bar: 4.3 });
  });

  it("loops from the bar line nearest the press to the one nearest the release", () => {
    expect(rulerRelease(4.2, 7.6, 160)).toEqual({ kind: "loop", startBar: 4, endBar: 8 });
  });

  it("loops the same bars when dragged right to left", () => {
    expect(rulerRelease(7.6, 4.2, -160)).toEqual({ kind: "loop", startBar: 4, endBar: 8 });
  });

  it("snaps both ends to the grid it receives", () => {
    expect(rulerRelease(4.6, 7.9, 160, 0.25)).toEqual({ kind: "loop", startBar: 4.5, endBar: 8 });
  });

  it("loops at least one bar", () => {
    expect(loopBarsBetween(5, 5)).toEqual([5, 6]);
  });
});

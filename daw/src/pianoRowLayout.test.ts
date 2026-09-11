import { describe, expect, it } from "vitest";

import { createPianoRowLayout } from "./pianoRowLayout";

describe("createPianoRowLayout", () => {
  it("keeps the normal descending fixed-row geometry when no pitch is expanded", () => {
    const layout = createPianoRowLayout({ minPitch: 36, maxPitch: 38, rowHeight: 10, expandedPitch: null, expandedHeight: 30 });
    expect(layout.totalHeight).toBe(30);
    expect([38, 37, 36].map(layout.pitchToY)).toEqual([0, 10, 20]);
    expect([38, 37, 36].map(layout.heightForPitch)).toEqual([10, 10, 10]);
    expect([0, 9.999, 10, 20, 29.999].map(layout.yToPitch)).toEqual([38, 38, 37, 36, 36]);
  });

  it("expands exactly one row and shifts only lower pitches", () => {
    const layout = createPianoRowLayout({ minPitch: 36, maxPitch: 38, rowHeight: 10, expandedPitch: 37, expandedHeight: 30 });
    expect(layout.totalHeight).toBe(50);
    expect(layout.pitchToY(38)).toBe(0);
    expect(layout.pitchToY(37)).toBe(10);
    expect(layout.pitchToY(36)).toBe(40);
    expect([38, 37, 36].map(layout.heightForPitch)).toEqual([10, 30, 10]);
  });

  it("maps every expansion boundary back to the correct pitch and clamps outside the roll", () => {
    const layout = createPianoRowLayout({ minPitch: 36, maxPitch: 38, rowHeight: 10, expandedPitch: 37, expandedHeight: 30 });
    expect([-100, 0, 9.999, 10, 39.999, 40, 49.999, 50, 999].map(layout.yToPitch))
      .toEqual([38, 38, 38, 37, 37, 36, 36, 36, 36]);
    expect(layout.pitchToY(999)).toBe(0);
    expect(layout.pitchToY(-999)).toBe(40);
  });

  it("moves the expansion cleanly up and down the roll", () => {
    const high = createPianoRowLayout({ minPitch: 36, maxPitch: 40, rowHeight: 8, expandedPitch: 39, expandedHeight: 24 });
    const low = createPianoRowLayout({ minPitch: 36, maxPitch: 40, rowHeight: 8, expandedPitch: 37, expandedHeight: 24 });
    expect(high.pitchToY(38)).toBe(32);
    expect(high.yToPitch(16)).toBe(39);
    expect(low.pitchToY(38)).toBe(16);
    expect(low.pitchToY(36)).toBe(48);
    expect(low.yToPitch(24)).toBe(37);
  });
});

import { describe, expect, it } from "vitest";

import { LOUDNESS_BAR_MAX, LOUDNESS_BAR_MIN, LOUDNESS_MARKS, loudnessBarFraction } from "./loudness";

describe("loudness bar", () => {
  it("runs from −40 LUFS at the empty end to 0 LUFS at the full end", () => {
    expect(LOUDNESS_BAR_MIN).toBe(-40);
    expect(LOUDNESS_BAR_MAX).toBe(0);
    expect(loudnessBarFraction(-40)).toBe(0);
    expect(loudnessBarFraction(-20)).toBe(0.5);
    expect(loudnessBarFraction(0)).toBe(1);
  });

  it("stays inside the bar for values beyond its ends", () => {
    expect(loudnessBarFraction(-70)).toBe(0);
    expect(loudnessBarFraction(3)).toBe(1);
  });

  it("is empty for silence", () => {
    expect(loudnessBarFraction(null)).toBe(0);
    expect(loudnessBarFraction(Number.NEGATIVE_INFINITY)).toBe(0);
    expect(loudnessBarFraction(Number.NaN)).toBe(0);
  });

  it("marks −23, −14 and −9 LUFS, in order, inside the bar", () => {
    expect(LOUDNESS_MARKS).toEqual([-23, -14, -9]);
    expect(LOUDNESS_MARKS.map(loudnessBarFraction)).toEqual([0.425, 0.65, 0.775]);
  });
});

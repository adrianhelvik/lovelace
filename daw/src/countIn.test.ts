import { describe, it, expect } from "vitest";
import { countInBeats, countInSeconds, countInLabel } from "./countIn";

describe("countInBeats", () => {
  it("multiplies bars by beats-per-bar", () => {
    expect(countInBeats(1, 4)).toBe(4);
    expect(countInBeats(2, 4)).toBe(8);
    expect(countInBeats(2, 3)).toBe(6);
  });
  it("is zero when count-in is off", () => {
    expect(countInBeats(0, 4)).toBe(0);
  });
  it("never goes negative", () => {
    expect(countInBeats(-1, 4)).toBe(0);
    expect(countInBeats(1, -4)).toBe(0);
  });
});

describe("countInSeconds", () => {
  it("converts beats to seconds at the tempo", () => {
    // 1 bar of 4/4 at 120 BPM = 4 beats × 0.5s = 2.0s.
    expect(countInSeconds(1, 4, 120)).toBeCloseTo(2.0, 9);
    // 2 bars of 4/4 at 60 BPM = 8 beats × 1s = 8.0s.
    expect(countInSeconds(2, 4, 60)).toBeCloseTo(8.0, 9);
    // 1 bar of 3/4 at 90 BPM = 3 × (2/3)s = 2.0s.
    expect(countInSeconds(1, 3, 90)).toBeCloseTo(2.0, 9);
  });
  it("matches beats × 60 / bpm exactly (must agree with the backend trim)", () => {
    const bars = 2, bpb = 4, bpm = 137;
    expect(countInSeconds(bars, bpb, bpm)).toBe(
      (countInBeats(bars, bpb) * 60) / bpm,
    );
  });
  it("is zero for a non-positive tempo or no count-in", () => {
    expect(countInSeconds(1, 4, 0)).toBe(0);
    expect(countInSeconds(0, 4, 120)).toBe(0);
  });
});

describe("countInLabel", () => {
  it("counts down bar.beat over a 2-bar 4/4 count-in", () => {
    const seq = Array.from({ length: 8 }, (_, i) => countInLabel(i, 2, 4));
    expect(seq).toEqual(["2.1", "2.2", "2.3", "2.4", "1.1", "1.2", "1.3", "1.4"]);
  });
  it("counts down a 1-bar 4/4 count-in", () => {
    expect(countInLabel(0, 1, 4)).toBe("1.1");
    expect(countInLabel(3, 1, 4)).toBe("1.4");
  });
  it("returns null once the count-in is complete", () => {
    expect(countInLabel(4, 1, 4)).toBeNull();
    expect(countInLabel(8, 2, 4)).toBeNull();
  });
  it("returns null when there is no count-in", () => {
    expect(countInLabel(0, 0, 4)).toBeNull();
  });
});

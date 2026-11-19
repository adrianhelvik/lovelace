import { describe, it, expect } from "vitest";
import { sliceLane, sliceWindow } from "./waveform";
import type { AudioPeaks } from "./types";

describe("sliceLane", () => {
  const lane = [0, 0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9];

  it("returns the whole lane when no window is given", () => {
    expect(sliceLane(lane)).toEqual(lane);
  });

  it("returns an empty lane unchanged", () => {
    expect(sliceLane([], { start: 0.2, end: 0.8 })).toEqual([]);
  });

  it("slices to the retained [start, end] fraction", () => {
    // 10 buckets: start 0.2 → floor(2)=2, end 0.6 → ceil(6)=6 → indices [2,6).
    expect(sliceLane(lane, { start: 0.2, end: 0.6 })).toEqual([0.2, 0.3, 0.4, 0.5]);
  });

  it("never returns an empty slice for a degenerate window", () => {
    // start == end would floor==ceil; hi is forced to lo+1 so ≥1 bucket shows.
    const s = sliceLane(lane, { start: 0.5, end: 0.5 });
    expect(s.length).toBeGreaterThanOrEqual(1);
  });

  it("clamps an out-of-range window to the lane bounds", () => {
    expect(sliceLane(lane, { start: -1, end: 5 })).toEqual(lane);
  });
});

describe("sliceWindow", () => {
  it("slices both lanes identically so stereo stays L/R-aligned", () => {
    const peaks: AudioPeaks = {
      left: [0, 0.2, 0.4, 0.6, 0.8],
      right: [1, 0.8, 0.6, 0.4, 0.2],
    };
    const w = { start: 0.2, end: 0.8 };
    const out = sliceWindow(peaks, w);
    // Same index range applied to both lanes: floor(1)=1 .. ceil(4)=4 → [1,4).
    expect(out.left).toEqual([0.2, 0.4, 0.6]);
    expect(out.right).toEqual([0.8, 0.6, 0.4]);
    expect(out.left.length).toBe(out.right!.length);
  });

  it("keeps right null for a mono source", () => {
    const peaks: AudioPeaks = { left: [0, 0.5, 1], right: null };
    const out = sliceWindow(peaks, { start: 0, end: 0.7 });
    expect(out.right).toBeNull();
  });

  it("returns whole lanes when no window is given", () => {
    const peaks: AudioPeaks = { left: [0, 1], right: [1, 0] };
    expect(sliceWindow(peaks)).toEqual(peaks);
  });
});

import { describe, it, expect } from "vitest";
import {
  sampleToBeat,
  thinSamples,
  dedupeByBeat,
  spliceCurveRange,
  recordIntoCurve,
  type RecSample,
} from "./automationRecord";
import type { AutoPoint } from "./types";

describe("sampleToBeat", () => {
  it("converts interleaved stereo samples to beats at 120bpm", () => {
    // 120bpm ⇒ 0.5s/beat ⇒ 44100*0.5 = 22050 samples/beat/channel.
    // 2 channels ⇒ 44100 interleaved samples per beat.
    expect(sampleToBeat(44100, 2, 44100, 120)).toBeCloseTo(1, 9);
    expect(sampleToBeat(88200, 2, 44100, 120)).toBeCloseTo(2, 9);
    expect(sampleToBeat(0, 2, 44100, 120)).toBe(0);
  });

  it("scales with tempo — faster bpm ⇒ more beats per sample", () => {
    expect(sampleToBeat(44100, 2, 44100, 240)).toBeCloseTo(2, 9);
    expect(sampleToBeat(44100, 2, 44100, 60)).toBeCloseTo(0.5, 9);
  });

  it("guards degenerate params", () => {
    expect(sampleToBeat(44100, 0, 44100, 120)).toBe(0);
    expect(sampleToBeat(44100, 2, 0, 120)).toBe(0);
    expect(sampleToBeat(44100, 2, 44100, 0)).toBe(0);
  });
});

describe("thinSamples", () => {
  it("keeps 0/1/2-length inputs unchanged", () => {
    expect(thinSamples([], 0.01)).toEqual([]);
    const one = [{ beat: 1, value: 0.5 }];
    expect(thinSamples(one, 0.01)).toEqual(one);
    const two = [
      { beat: 0, value: 0 },
      { beat: 4, value: 1 },
    ];
    expect(thinSamples(two, 0.01)).toEqual(two);
  });

  it("collapses a perfectly collinear ramp to its endpoints", () => {
    const ramp: RecSample[] = [
      { beat: 0, value: 0 },
      { beat: 1, value: 0.25 },
      { beat: 2, value: 0.5 },
      { beat: 3, value: 0.75 },
      { beat: 4, value: 1 },
    ];
    expect(thinSamples(ramp, 0.001)).toEqual([
      { beat: 0, value: 0 },
      { beat: 4, value: 1 },
    ]);
  });

  it("keeps a point whose deviation exceeds the tolerance", () => {
    const peak: RecSample[] = [
      { beat: 0, value: 0 },
      { beat: 2, value: 1 }, // deviates 1.0 from the flat 0→0 line
      { beat: 4, value: 0 },
    ];
    expect(thinSamples(peak, 0.1)).toEqual(peak);
  });

  it("drops a point whose deviation is within tolerance", () => {
    const nearFlat: RecSample[] = [
      { beat: 0, value: 0 },
      { beat: 2, value: 0.05 }, // within 0.1 of the flat line
      { beat: 4, value: 0 },
    ];
    expect(thinSamples(nearFlat, 0.1)).toEqual([
      { beat: 0, value: 0 },
      { beat: 4, value: 0 },
    ]);
  });

  it("always keeps first and last even when the middle collapses", () => {
    const out = thinSamples(
      [
        { beat: 0, value: 0.3 },
        { beat: 1, value: 0.3 },
        { beat: 2, value: 0.3 },
        { beat: 3, value: 0.3 },
      ],
      0.01,
    );
    expect(out).toEqual([
      { beat: 0, value: 0.3 },
      { beat: 3, value: 0.3 },
    ]);
  });

  it("preserves multiple significant corners (recursive split)", () => {
    const zig: RecSample[] = [
      { beat: 0, value: 0 },
      { beat: 1, value: 1 },
      { beat: 2, value: 0 },
      { beat: 3, value: 1 },
      { beat: 4, value: 0 },
    ];
    // Every interior point is a sharp corner; none should be dropped.
    expect(thinSamples(zig, 0.1)).toEqual(zig);
  });
});

describe("dedupeByBeat", () => {
  it("sorts by beat and keeps the last value at a shared beat", () => {
    const out = dedupeByBeat([
      { beat: 2, value: 0.2 },
      { beat: 0, value: 0.0 },
      { beat: 2, value: 0.9 }, // same beat as first — wins
      { beat: 1, value: 0.1 },
    ]);
    expect(out).toEqual([
      { beat: 0, value: 0.0 },
      { beat: 1, value: 0.1 },
      { beat: 2, value: 0.9 },
    ]);
  });
});

describe("spliceCurveRange", () => {
  const base: AutoPoint[] = [
    { beat: 0, value: 0.1 },
    { beat: 4, value: 0.2 },
    { beat: 8, value: 0.3 },
    { beat: 12, value: 0.4 },
  ];

  it("replaces points inside the range and preserves those outside", () => {
    const gesture: AutoPoint[] = [
      { beat: 5, value: 0.9 },
      { beat: 7, value: 0.8 },
    ];
    const out = spliceCurveRange(base, gesture, 5, 7);
    expect(out).toEqual([
      { beat: 0, value: 0.1 },
      { beat: 4, value: 0.2 },
      { beat: 5, value: 0.9 },
      { beat: 7, value: 0.8 },
      { beat: 8, value: 0.3 },
      { beat: 12, value: 0.4 },
    ]);
  });

  it("removes existing points at the range boundaries (inclusive)", () => {
    const gesture: AutoPoint[] = [
      { beat: 4, value: 0.5 },
      { beat: 8, value: 0.6 },
    ];
    const out = spliceCurveRange(base, gesture, 4, 8);
    // The old beat-4 and beat-8 points are replaced; the beat-0 and beat-12 stay.
    expect(out).toEqual([
      { beat: 0, value: 0.1 },
      { beat: 4, value: 0.5 },
      { beat: 8, value: 0.6 },
      { beat: 12, value: 0.4 },
    ]);
  });

  it("writes into an empty curve", () => {
    const gesture: AutoPoint[] = [
      { beat: 1, value: 0.2 },
      { beat: 3, value: 0.7 },
    ];
    expect(spliceCurveRange([], gesture, 1, 3)).toEqual(gesture);
  });

  it("tolerates a reversed range order", () => {
    const gesture: AutoPoint[] = [{ beat: 6, value: 0.5 }];
    const out = spliceCurveRange(base, gesture, 7, 5);
    expect(out).toEqual([
      { beat: 0, value: 0.1 },
      { beat: 4, value: 0.2 },
      { beat: 6, value: 0.5 },
      { beat: 8, value: 0.3 },
      { beat: 12, value: 0.4 },
    ]);
  });
});

describe("recordIntoCurve", () => {
  it("thins the gesture and splices it over its own beat range", () => {
    const existing: AutoPoint[] = [
      { beat: 0, value: 0 },
      { beat: 16, value: 0 },
    ];
    const samples: RecSample[] = [
      { beat: 4, value: 0 },
      { beat: 5, value: 0.25 },
      { beat: 6, value: 0.5 }, // collinear ramp 4→8 collapses
      { beat: 7, value: 0.75 },
      { beat: 8, value: 1 },
    ];
    const out = recordIntoCurve(existing, samples, 0.001);
    expect(out).toEqual([
      { beat: 0, value: 0 },
      { beat: 4, value: 0 },
      { beat: 8, value: 1 },
      { beat: 16, value: 0 },
    ]);
  });

  it("leaves the curve untouched for an empty gesture", () => {
    const existing: AutoPoint[] = [{ beat: 0, value: 0.5 }];
    expect(recordIntoCurve(existing, [], 0.01)).toEqual(existing);
  });

  it("round-trips as plain linear AutoPoints (no curve field)", () => {
    const out = recordIntoCurve(
      [],
      [
        { beat: 0, value: 0 },
        { beat: 2, value: 1 },
      ],
      0.01,
    );
    expect(out).toEqual([
      { beat: 0, value: 0 },
      { beat: 2, value: 1 },
    ]);
    // No `curve` key ⇒ serializes identically to hand-drawn linear automation.
    expect(out.every((p) => !("curve" in p))).toBe(true);
  });
});

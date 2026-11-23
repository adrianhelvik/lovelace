import { describe, expect, it } from "vitest";
import { addWarpMarker, hitBeats, moveWarpMarker, removeWarpMarker, resetWarpMarkers, snapBeat } from "./warpMarkers";
import { followBeatAt } from "./warp";

const plain = { tempo: 120, markers: [] };

describe("warp markers", () => {
  it("adds a marker where it changes nothing that plays", () => {
    const f = addWarpMarker(plain, 1.03);
    expect(f.markers).toEqual([{ at: 1.03, beat: 2.06 }]);
    expect(followBeatAt(f, 1.5)).toBeCloseTo(followBeatAt(plain, 1.5), 9);
  });

  it("does not add a second marker on the same place", () => {
    const f = addWarpMarker(addWarpMarker(plain, 1), 1.002);
    expect(f.markers).toHaveLength(1);
  });

  it("pulls a late hit onto its beat by moving its marker", () => {
    // The hit of beat 2 is 30 ms late, at 1.03 s.
    let f = addWarpMarker(plain, 0.5);
    f = addWarpMarker(f, 1.03);
    f = addWarpMarker(f, 1.5);
    f = moveWarpMarker(f, 1, 2);
    expect(followBeatAt(f, 1.03)).toBeCloseTo(2, 9);
    // The beats on either side stay where they were.
    expect(followBeatAt(f, 0.5)).toBeCloseTo(1, 9);
    expect(followBeatAt(f, 1.5)).toBeCloseTo(3, 9);
  });

  it("keeps a moved marker between its neighbours", () => {
    let f = addWarpMarker(addWarpMarker(plain, 0.5), 1);
    f = moveWarpMarker(f, 1, 0.2);
    expect(f.markers[1]!.beat).toBeGreaterThan(f.markers[0]!.beat);
  });

  it("removes a marker and resets them all", () => {
    const f = addWarpMarker(addWarpMarker(plain, 0.5), 1);
    expect(removeWarpMarker(f, 0).markers).toEqual([{ at: 1, beat: 2 }]);
    expect(resetWarpMarkers(f).markers).toEqual([]);
  });

  it("places the hits of the file on the clip's beats", () => {
    expect(hitBeats(plain, [0.5, 1.03, 3], 0.5)).toEqual([0, 1.06, 5]);
  });

  it("snaps to the 16th-note grid", () => {
    expect(snapBeat(1.93, 0.25)).toBe(2);
  });
});

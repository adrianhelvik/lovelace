import { describe, it, expect } from "vitest";
import type { Note } from "./types";
import {
  laneDisplay,
  laneWrite,
  laneKey,
  laneFromKey,
  laneLabel,
  customAttrLanes,
  VELOCITY_LANE,
  PAN_LANE,
} from "./expressionLane";

function note(partial: Partial<Note> = {}): Note {
  return { pitch: 60, start_beats: 0, length_beats: 1, velocity: 0.8, ...partial };
}

describe("laneDisplay", () => {
  it("reads velocity directly", () => {
    expect(laneDisplay(note({ velocity: 0.5 }), VELOCITY_LANE)).toBe(0.5);
  });

  it("maps pan −1..+1 onto 0..1 with centre mid-strip", () => {
    expect(laneDisplay(note({ attributes: { pan: -1 } }), PAN_LANE)).toBeCloseTo(0);
    expect(laneDisplay(note(), PAN_LANE)).toBeCloseTo(0.5); // no attr → centre
    expect(laneDisplay(note({ attributes: { pan: 1 } }), PAN_LANE)).toBeCloseTo(1);
    expect(laneDisplay(note({ attributes: { pan: 0.5 } }), PAN_LANE)).toBeCloseTo(0.75);
  });

  it("reads a custom attribute as a 0..1 magnitude", () => {
    const lane = { kind: "attr" as const, name: "dirt" };
    expect(laneDisplay(note({ attributes: { dirt: 0.3 } }), lane)).toBeCloseTo(0.3);
    expect(laneDisplay(note(), lane)).toBe(0); // absent → floor
  });

  it("clamps out-of-range values for display", () => {
    expect(laneDisplay(note({ velocity: 2 }), VELOCITY_LANE)).toBe(1);
    expect(laneDisplay(note({ attributes: { pan: -5 } }), PAN_LANE)).toBe(0);
  });
});

describe("laneWrite round-trips through laneDisplay", () => {
  for (const v of [0, 0.25, 0.5, 0.75, 1]) {
    it(`velocity ${v}`, () => {
      const n = laneWrite(note(), VELOCITY_LANE, v);
      expect(laneDisplay(n, VELOCITY_LANE)).toBeCloseTo(v);
    });
    it(`pan ${v}`, () => {
      const n = laneWrite(note(), PAN_LANE, v);
      expect(laneDisplay(n, PAN_LANE)).toBeCloseTo(v);
    });
  }
});

describe("laneWrite pan semantics", () => {
  it("stores −1..+1 in attributes.pan", () => {
    expect(laneWrite(note(), PAN_LANE, 1).attributes?.pan).toBeCloseTo(1);
    expect(laneWrite(note(), PAN_LANE, 0).attributes?.pan).toBeCloseTo(-1);
  });

  it("clears the pan attribute when drawn to centre (keeps a plain note clean)", () => {
    const n = laneWrite(note({ attributes: { pan: 0.4 } }), PAN_LANE, 0.5);
    expect(n.attributes).toBeUndefined();
  });

  it("does not touch velocity when writing pan", () => {
    expect(laneWrite(note({ velocity: 0.42 }), PAN_LANE, 0.9).velocity).toBe(0.42);
  });
});

describe("laneWrite attr semantics", () => {
  it("writes and preserves other attributes", () => {
    const lane = { kind: "attr" as const, name: "dirt" };
    const n = laneWrite(note({ attributes: { pan: 0.5, glide: 0.1 } }), lane, 0.7);
    expect(n.attributes).toEqual({ pan: 0.5, glide: 0.1, dirt: 0.7 });
  });
});

describe("lane key encode/decode", () => {
  it("round-trips every lane kind", () => {
    for (const lane of [VELOCITY_LANE, PAN_LANE, { kind: "attr" as const, name: "dirt" }]) {
      expect(laneFromKey(laneKey(lane))).toEqual(lane);
    }
  });

  it("labels the lane by name", () => {
    expect(laneLabel(VELOCITY_LANE)).toBe("velocity");
    expect(laneLabel({ kind: "attr", name: "glide" })).toBe("glide");
  });
});

describe("customAttrLanes", () => {
  it("collects numeric attrs except pan/velocity, sorted, deduped", () => {
    const notes = [
      note({ attributes: { pan: 0.2, dirt: 0.5 } }),
      note({ attributes: { glide: 0.1, dirt: 0.9 } }),
    ];
    expect(customAttrLanes(notes)).toEqual([
      { kind: "attr", name: "dirt" },
      { kind: "attr", name: "glide" },
    ]);
  });

  it("is empty for plain notes", () => {
    expect(customAttrLanes([note(), note()])).toEqual([]);
  });
});

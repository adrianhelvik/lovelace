import { describe, expect, it } from "vitest";
import type { Note } from "./types";
import {
  DEFAULT_BEND,
  DEFAULT_TREMOLO,
  DEFAULT_VIBRATO,
  readNoteExpressions,
  withBend,
  withPeriodicExpression,
  withExpressionPoints,
  withExpressionEndpoints,
  expressionValueAt,
} from "./noteExpression";

const note = (): Note => ({ pitch: 67, start_beats: 0, length_beats: 4, velocity: 0.8 });

describe("note expression storage", () => {
  it("round-trips bend without disturbing ordinary attributes", () => {
    const source = { ...note(), attributes: { pan: -0.2, dirt: 0.4 } };
    const edited = withBend(source, DEFAULT_BEND);
    expect(readNoteExpressions(edited).bend).toEqual(DEFAULT_BEND);
    expect(edited.attributes?.pan).toBe(-0.2);
    expect(edited.attributes?.dirt).toBe(0.4);
    const cleared = withBend(edited, undefined);
    expect(cleared.attributes).toEqual({ pan: -0.2, dirt: 0.4 });
    expect(cleared.expression).toBeUndefined();
  });

  it("keeps tempo-synced and free-running rates distinct", () => {
    const expressive = withPeriodicExpression(
      withPeriodicExpression(note(), "vibrato", DEFAULT_VIBRATO),
      "tremolo",
      { ...DEFAULT_TREMOLO, rate: { kind: "hz", value: 5.5 } },
    );
    expect(readNoteExpressions(expressive).vibrato).toEqual(DEFAULT_VIBRATO);
    expect(readNoteExpressions(expressive).tremolo?.rate).toEqual({ kind: "hz", value: 5.5 });
  });
});


describe("note-relative free-point envelopes", () => {
  it("normalizes unordered and duplicate points and holds the boundary values", () => {
    const range = withExpressionPoints(DEFAULT_BEND, [
      { position: 0.75, value: 9 }, { position: 0.25, value: 2 },
      { position: 0.25, value: 4 }, { position: NaN, value: 3 },
    ]);
    expect(range.points).toEqual([
      { position: 0, value: 4 }, { position: 0.25, value: 4 },
      { position: 0.75, value: 9 }, { position: 1, value: 9 },
    ]);
    expect([range.from, range.to]).toEqual([4, 9]);
    expect(expressionValueAt(range, -1)).toBe(4);
    expect(expressionValueAt(range, 2)).toBe(9);
  });

  it("uses every point and applies easing independently inside each segment", () => {
    const range = withExpressionPoints(DEFAULT_BEND, [
      { position: 0, value: 0 }, { position: 0.5, value: 12 }, { position: 1, value: 0 },
    ]);
    expect(expressionValueAt({ ...range, from: 90, to: 90 }, 0.25)).toBe(3);
    expect(expressionValueAt(range, 0.5)).toBe(12);
    expect(expressionValueAt(range, 0.75)).toBe(9);
    expect(expressionValueAt({ ...range, points: [{ position: 0, value: 90 }] }, 0.5)).toBe(0);
  });

  it("legacy endpoint edits update endpoints without erasing interior gestures", () => {
    const range = withExpressionPoints(DEFAULT_BEND, [
      { position: 0, value: 0 }, { position: 0.5, value: 12 }, { position: 1, value: 0 },
    ]);
    const edited = withBend(withBend(note(), range), { ...range, to: 7 });
    expect(edited.expression?.bend?.points?.map(p => p.value)).toEqual([0, 12, 7]);
    expect(withExpressionEndpoints(range, -3, 5).points?.map(p => p.value)).toEqual([-3, 12, 5]);
    const tremolo = { ...DEFAULT_TREMOLO, depth: range };
    const updated = withPeriodicExpression(withPeriodicExpression(note(), "tremolo", tremolo), "tremolo", { ...tremolo, depth: { ...range, from: 1 } });
    expect(updated.expression?.tremolo?.depth.points?.[0]?.value).toBe(1);
    expect(range.points?.[0]!.value).toBe(0);
  });
});

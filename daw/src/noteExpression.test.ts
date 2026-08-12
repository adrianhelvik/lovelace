import { describe, expect, it } from "vitest";
import type { Note } from "./types";
import {
  DEFAULT_BEND,
  DEFAULT_TREMOLO,
  DEFAULT_VIBRATO,
  readNoteExpressions,
  withBend,
  withPeriodicExpression,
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

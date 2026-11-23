import { describe, expect, it } from "vitest";
import { glideLines } from "./glideLines";
import { POLY, type Voicing } from "./synthShape";
import type { Note } from "./types";

const note = (pitch: number, start: number, length: number): Note => ({ pitch, start_beats: start, length_beats: length, velocity: 0.8 });

describe("the glide lines of the piano roll", () => {
  // At 120 BPM a beat lasts 0.5 s, so a glide of 250 ms lasts half a beat.
  const glide = (change: Partial<Voicing>): Voicing => ({ ...POLY, glide: 0.25, ...change });

  it("draws no line for a sound that does not glide", () => {
    expect(glideLines([note(57, 0, 1), note(69, 1, 1)], POLY, 120)).toEqual([]);
  });

  it("draws a line from each note's pitch to the next note's, over the glide time", () => {
    expect(glideLines([note(57, 0, 1), note(69, 2, 1), note(64, 4, 1)], glide({}), 120)).toEqual([
      { fromPitch: 57, toPitch: 69, startBeat: 2, endBeat: 2.5 },
      { fromPitch: 69, toPitch: 64, startBeat: 4, endBeat: 4.5 },
    ]);
  });

  it("draws a line only between overlapping notes when the glide is only on overlapping notes", () => {
    const notes = [note(57, 0, 1.5), note(69, 1, 1), note(64, 4, 1)];
    expect(glideLines(notes, glide({ mode: "mono", legatoGlide: true }), 120)).toEqual([
      { fromPitch: 57, toPitch: 69, startBeat: 1, endBeat: 1.5 },
    ]);
  });

  it("follows the notes in time, whatever their order in the clip, and skips muted notes", () => {
    const notes = [note(64, 4, 1), { ...note(60, 3, 1), muted: true }, note(57, 0, 1)];
    expect(glideLines(notes, glide({}), 120)).toEqual([{ fromPitch: 57, toPitch: 64, startBeat: 4, endBeat: 4.5 }]);
  });

  it("draws no line to a note at the same pitch", () => {
    expect(glideLines([note(57, 0, 1), note(57, 1, 1)], glide({}), 120)).toEqual([]);
  });
});

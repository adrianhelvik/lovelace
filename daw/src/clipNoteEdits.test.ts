import { describe, expect, it } from "vitest";

import { cropClipNotesToSpan, fitClipLengthToNotes, trimClipLeadingSilence } from "./clipNoteEdits";
import type { Clip, Note } from "./types";

function note(start_beats: number, length_beats: number, muted = false): Note {
  return { pitch: 60, start_beats, length_beats, velocity: 0.8, muted };
}

function clip(notes: Note[], length_bars = 1): Clip {
  return { id: 1, start_bars: 2, length_bars, notes };
}

describe("clip note edits", () => {
  it("crops notes to the current meter's clip span", () => {
    const source = clip([note(-0.25, 1), note(2.5, 1), note(3, 1), note(1, 0)], 1);
    const cropped = cropClipNotesToSpan(source, 3);

    expect(cropped.notes).toMatchObject([
      { start_beats: 0, length_beats: 1 },
      { start_beats: 2.5, length_beats: 0.5 },
    ]);
    expect(source.notes).toHaveLength(4);
  });

  it("fits to audible note ends, leaving empty and already fitting clips alone", () => {
    const source = clip([note(0, 12, true), note(3, 1.1)], 4);
    const empty = clip([], 4);
    expect(fitClipLengthToNotes(source, 3).length_bars).toBe(2);
    expect(fitClipLengthToNotes(clip([note(0, 1, true)], 4), 3).length_bars).toBe(4);
    expect(fitClipLengthToNotes(empty, 3)).toBe(empty);
  });

  it("trims leading silence without changing audible note positions", () => {
    const source = clip([note(1.5, 1), note(3, 0.5)], 3);
    const trimmed = trimClipLeadingSilence(source, 3);

    expect(trimmed).toMatchObject({ start_bars: 2.5, length_bars: 2.5 });
    expect(trimmed.notes.map((item) => item.start_beats)).toEqual([0, 1.5]);
    expect(source.start_bars * 3 + source.notes[1]!.start_beats)
      .toBe(trimmed.start_bars * 3 + trimmed.notes[1]!.start_beats);
  });

  it("does not trim loops, muted-only clips, or clips that would collapse", () => {
    const looping = { ...clip([note(1, 1)]), loop: true };
    const muted = clip([note(1, 1, true)]);
    const tooShort = clip([note(2.99, 0.1)]);
    expect(trimClipLeadingSilence(looping, 3)).toBe(looping);
    expect(trimClipLeadingSilence(muted, 3)).toBe(muted);
    expect(trimClipLeadingSilence(tooShort, 3)).toBe(tooShort);
  });
});

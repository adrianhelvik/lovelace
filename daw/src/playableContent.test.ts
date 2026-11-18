import { describe, expect, it } from "vitest";

import { nothingToPlayMessage } from "./playableContent";
import type { Note } from "./types";

const note = (overrides: Partial<Note> = {}): Note => ({
  pitch: 60, start_beats: 0, length_beats: 1, velocity: 0.8, ...overrides,
});

describe("nothing to play", () => {
  it("names an empty phrase", () => {
    expect(nothingToPlayMessage("Phrase 1", { notes: [] }, 4)).toBe("Phrase 1 has no notes yet.");
  });

  it("lets a phrase with one sounding note play", () => {
    expect(nothingToPlayMessage("Phrase 1", { notes: [note({ muted: true }), note({ start_beats: 2 })] }, 4)).toBeNull();
  });

  it("lets an audio phrase play without notes", () => {
    expect(nothingToPlayMessage("Kick loop", { notes: [], audio: "kick.wav" }, 4)).toBeNull();
  });

  it("treats a blank audio path as no audio", () => {
    expect(nothingToPlayMessage("Kick loop", { notes: [], audio: "  " }, 4)).toBe("Kick loop has no notes yet.");
  });

  it("says when every note is muted, because the engine skips muted notes", () => {
    expect(nothingToPlayMessage("Bass", { notes: [note({ muted: true }), note({ muted: true, start_beats: 1 })] }, 4))
      .toBe("Every note in Bass is muted.");
  });

  it("says when every note starts at or after the phrase end, because the engine drops those notes", () => {
    expect(nothingToPlayMessage("Bass", { notes: [note({ start_beats: 4 }), note({ start_beats: 6 })] }, 4))
      .toBe("Bass has no notes before its end.");
  });

  it("ignores notes with no length", () => {
    expect(nothingToPlayMessage("Bass", { notes: [note({ length_beats: 0 })] }, 4))
      .toBe("Bass has no notes before its end.");
  });
});

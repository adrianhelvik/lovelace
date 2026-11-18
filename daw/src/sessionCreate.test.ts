import { describe, expect, it } from "vitest";
import { addEmptyClip, clipAddBlockedReason } from "./sessionCreate";
import type { Session, Track } from "./types";

function session(track: Partial<Track> = {}): Session {
  return {
    bpm: 120,
    time_signature: [4, 4],
    tracks: [{ id: 1, name: "Piano 1", instrument: "sine(@pitch)", clips: [], ...track }],
  };
}

describe("addEmptyClip", () => {
  it("adds a one-bar clip where the user asked", () => {
    const result = addEmptyClip(session(), 1, 2);
    expect(result?.session.tracks[0]!.clips).toEqual([
      { id: result!.clipId, start_bars: 2, length_bars: 1, notes: [] },
    ]);
  });

  it("leaves a locked track unchanged", () => {
    expect(addEmptyClip(session({ locked: true }), 1, 2)).toBeNull();
  });

  it("refuses a track that does not exist", () => {
    expect(addEmptyClip(session(), 99, 0)).toBeNull();
  });
});

describe("clipAddBlockedReason", () => {
  it("explains why a locked track takes no new clips", () => {
    expect(clipAddBlockedReason({ id: 1, name: "Piano 1", instrument: "", clips: [], locked: true })).toBe("Track is locked");
  });

  it("allows an unlocked track", () => {
    expect(clipAddBlockedReason({ id: 1, name: "Piano 1", instrument: "", clips: [] })).toBeNull();
  });
});

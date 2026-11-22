import { describe, expect, it } from "vitest";
import type { Session } from "./types";
import { placeForNewPhrase } from "./soundTrack";

const song = (overrides: Partial<Session> = {}): Session => ({
  bpm: 120, time_signature: [4, 4],
  instruments: [{ id: 1, name: "Arp", expression: "saw(@pitch)" }, { id: 2, name: "Pad", expression: "sine(@pitch)" }],
  patterns: [{ id: 10, name: "Phrase 6", instrument_id: 1, length_beats: 16, notes: [] }],
  tracks: [
    { id: 5, name: "Pad", instrument: "sine(@pitch)", clips: [] },
    { id: 6, name: "Arp", instrument: "saw(@pitch)", effects: [{ kind: "delay", params: [0.25, 0.4, 0.3] }],
      clips: [{ id: 60, pattern_id: 10, start_bars: 0, length_bars: 4, notes: [] }, { id: 61, pattern_id: 10, start_bars: 8, length_bars: 3.5, notes: [] }] },
  ],
  ...overrides,
} as Session);

describe("where a new phrase for a sound goes", () => {
  it("goes on the track that already plays the sound, after its last clip", () => {
    expect(placeForNewPhrase(song(), 1)).toEqual({ trackId: 6, startBars: 12 });
  });

  it("asks for a new track when no track plays the sound", () => {
    expect(placeForNewPhrase(song(), 2)).toBeUndefined();
  });

  it("skips a locked track", () => {
    const locked = song();
    locked.tracks[1]!.locked = true;
    expect(placeForNewPhrase(locked, 1)).toBeUndefined();
  });
});

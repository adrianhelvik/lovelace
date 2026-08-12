import { describe, expect, it } from "vitest";

import { contextForClipSelection } from "./selectionContext";
import type { Session } from "./types";

const session: Session = {
  bpm: 120,
  time_signature: [4, 4],
  master_volume: 1,
  tracks: [
    {
      id: 10,
      name: "Bass",
      instrument: "sine(@pitch)",
      clips: [
        { id: 100, start_bars: 0, length_bars: 1, notes: [] },
        { id: 101, start_bars: 1, length_bars: 1, notes: [] },
      ],
    },
    {
      id: 20,
      name: "Lead",
      instrument: "saw(@pitch)",
      clips: [{ id: 200, start_bars: 0, length_bars: 1, notes: [] }],
    },
  ],
};

describe("clip selection context", () => {
  it("targets the shared parent of one or many same-track clips", () => {
    expect(contextForClipSelection(session, new Set([100, 101]))).toEqual({
      trackIds: [10],
      browserTargetTrackId: 10,
    });
  });

  it("keeps cross-track selection but refuses an ambiguous browser target", () => {
    expect(contextForClipSelection(session, new Set([200, 100]))).toEqual({
      trackIds: [10, 20],
      browserTargetTrackId: null,
    });
  });
});

import { describe, expect, it } from "vitest";

import { preparePresetAudition } from "./presetAudition";
import type { Session } from "./types";

const session: Session = {
  bpm: 120,
  time_signature: [4, 4],
  master_volume: 1,
  tracks: [
    {
      id: 1,
      name: "Lead",
      instrument: "sine(@pitch)",
      clips: [
        {
          id: 10,
          start_bars: 0,
          length_bars: 1,
          notes: [{ pitch: 67, start_beats: 0, duration_beats: 1 }],
        },
      ],
    },
    { id: 2, name: "Bass", instrument: "saw(@pitch)", clips: [] },
  ],
};

describe("preset audition isolation", () => {
  it("prepares the candidate against real track material without mutating the project", () => {
    const audition = preparePresetAudition(session, 1, "square(@pitch)");

    expect(audition?.pitch).toBe(67);
    expect(audition?.session.tracks[0]?.instrument).toBe("square(@pitch)");
    expect(audition?.session.tracks[1]).toBe(session.tracks[1]);
    expect(session.tracks[0]?.instrument).toBe("sine(@pitch)");
  });

  it("uses middle C for an empty track and rejects a missing destination", () => {
    expect(preparePresetAudition(session, 2, "tri(@pitch)")?.pitch).toBe(60);
    expect(preparePresetAudition(session, 99, "tri(@pitch)")).toBeNull();
  });
});

import { describe, expect, it } from "vitest";

import { mixViewOf } from "./mixView";
import type { Session } from "./types";

const session = {
  bpm: 128,
  time_signature: [4, 4],
  master_volume: 0.8,
  master_muted: true,
  tracks: [
    {
      id: 1,
      name: "Bass",
      instrument: "saw(@pitch)",
      clips: [{ id: 5, start_bars: 0, length_bars: 4, notes: [{ pitch: 40, start_beats: 0, length_beats: 1, velocity: 0.8 }] }],
      volume: 1.5,
      pan: -0.25,
      solo: true,
      group_id: 9,
      automation: {
        volume: [{ beat: 0, value: 1 }, { beat: 4, value: 0.5 }],
        transpose: [{ beat: 0, value: 0 }, { beat: 4, value: 12 }],
      },
    },
    { id: 9, name: "Folder", instrument: "", clips: [], is_group: true, volume: 0.5, muted: true },
  ],
} as unknown as Session;

describe("mixViewOf", () => {
  it("carries every fader, pan, mute and solo, and the volume and pan curves", () => {
    const view = mixViewOf(session);
    expect(view.master_volume).toBe(0.8);
    expect(view.master_muted).toBe(true);
    expect(view.tracks[0]).toEqual({
      id: 1,
      is_group: false,
      group_id: 9,
      volume: 1.5,
      pan: -0.25,
      muted: false,
      solo: true,
      solo_defeat: false,
      automation: { volume: [{ beat: 0, value: 1 }, { beat: 4, value: 0.5 }] },
    });
    expect(view.tracks[1]).toMatchObject({ id: 9, is_group: true, volume: 0.5, muted: true });
  });

  it("carries the effect chains, with a shared chain in place of the track's own", () => {
    const lpf = { kind: "lpf", params: [800, 0.2], enabled: true };
    const verb = { kind: "reverb", params: [0.5, 0.4, 0.3], enabled: true };
    const withFx = {
      ...session,
      master_effects: [verb],
      buses: [{ id: 3, name: "drums", inputs: [1], effects: [lpf] }],
      effect_chains: [{ id: 4, effects: [verb] }],
      tracks: [{ ...session.tracks[0], effects: [lpf], effect_chain_id: 4, fx_bypass: true }, session.tracks[1]],
    } as unknown as Session;
    expect(mixViewOf(withFx).effects).toEqual({
      master: [verb],
      master_bypass: false,
      buses: [{ name: "drums", effects: [lpf] }],
      tracks: [{ id: 1, effects: [verb], bypass: true }],
    });
  });

  it("leaves out notes and clips", () => {
    expect(JSON.stringify(mixViewOf(session))).not.toContain("notes");
  });
});

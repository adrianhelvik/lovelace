import { describe, expect, it } from "vitest";
import {
  NEW_DUCK, alreadyDucks, duckChipLabel, duckEndLabel, duckTriggerChoices, ducksOnTrack, ducksWithoutTracks,
  trackOfDuckEnd, withDuckChanged, withTrackDuck,
} from "./trackDucks";
import type { Bus, Duck, Track } from "./types";

const track = (id: number, name: string, extra: Partial<Track> = {}): Track => ({ id, name, instrument: "sine(@pitch)", clips: [], ...extra });
const kick = track(1, "Kick");
const pad = track(3, "Pad");
const bass = track(2, "Bass");
const folder = track(9, "Drums", { is_group: true });
const tracks = [kick, bass, pad, folder];

describe("a duck from one track to another", () => {
  it("names both tracks by id, so it needs no bus and survives a rename", () => {
    const ducks = withTrackDuck([], pad, kick);
    expect(ducks).toEqual([{ trigger: "t_1", target: "t_3", ...NEW_DUCK, modified: true }]);
  });

  it("is not added twice", () => {
    const once = withTrackDuck([], pad, kick);
    expect(withTrackDuck(once, pad, kick)).toEqual(once);
  });

  it("counts a duck that names the tracks by their track names as the same duck", () => {
    const byName: Duck[] = [{ trigger: "Kick", target: "Pad", amount_db: -6 }];
    expect(alreadyDucks(kick, pad, byName)).toBe(true);
    expect(withTrackDuck(byName, pad, kick)).toEqual(byName);
  });
});

describe("the ducks on a track", () => {
  const ducks: Duck[] = [
    { trigger: "kick_bus", target: "pad_bus", amount_db: -8 },
    { trigger: "t_1", target: "t_3", amount_db: -8 },
    { trigger: "Bass", target: "Pad", amount_db: -3 },
    { trigger: "t_3", target: "t_2", amount_db: -4 },
  ];

  it("lists the ducks that target the track by id or by name, with their place in the list", () => {
    expect(ducksOnTrack(pad, ducks)).toEqual([{ duck: ducks[1], index: 1 }, { duck: ducks[2], index: 2 }]);
    expect(ducksOnTrack(kick, ducks)).toEqual([]);
  });

  it("says the trigger by its track name", () => {
    expect(duckChipLabel(ducks[1]!, tracks)).toBe("ducked by Kick −8 dB");
    expect(duckChipLabel(ducks[2]!, tracks)).toBe("ducked by Bass −3 dB");
  });

  it("says a bus end by the bus name", () => {
    expect(duckEndLabel("kick_bus", tracks)).toBe("kick_bus");
    expect(trackOfDuckEnd("kick_bus", tracks)).toBeUndefined();
  });

  it("does not take a folder for a duck end", () => {
    expect(trackOfDuckEnd("t_9", tracks)).toBeUndefined();
  });
});

describe("the tracks that can trigger a duck", () => {
  it("are every other track that is not a folder", () => {
    expect(duckTriggerChoices(pad, tracks).map((t) => t.name)).toEqual(["Kick", "Bass"]);
  });
});

describe("a duck edit", () => {
  it("changes only the duck at its place and marks it edited", () => {
    const ducks: Duck[] = [
      { trigger: "t_1", target: "t_3", amount_db: -8, source: "duck { … }", modified: false },
      { trigger: "t_2", target: "t_3", amount_db: -4 },
    ];
    const next = withDuckChanged(ducks, 0, { amount_db: -12, release_ms: 200 });
    expect(next[0]).toEqual({ ...ducks[0], amount_db: -12, release_ms: 200, modified: true });
    expect(next[1]).toBe(ducks[1]);
  });
});

describe("removing tracks", () => {
  const buses: Bus[] = [{ id: 1, name: "Kick", inputs: [] }];

  it("drops the ducks that name a removed track, so the render finds every name", () => {
    const ducks: Duck[] = [
      { trigger: "t_1", target: "t_3", amount_db: -8 },
      { trigger: "t_2", target: "pad_bus", amount_db: -8 },
      { trigger: "Pad", target: "t_2", amount_db: -8 },
    ];
    expect(ducksWithoutTracks(ducks, tracks, new Set([3]), [])).toEqual([ducks[1]]);
  });

  it("keeps a duck whose name a bus or a kept track still has", () => {
    const twin = track(4, "Pad");
    const ducks: Duck[] = [
      { trigger: "Kick", target: "t_2", amount_db: -8 },
      { trigger: "t_2", target: "Pad", amount_db: -8 },
    ];
    expect(ducksWithoutTracks(ducks, [...tracks, twin], new Set([1, 3]), buses)).toEqual(ducks);
  });
});

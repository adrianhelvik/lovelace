import { describe, expect, it } from "vitest";
import {
  NEW_DUCK, alreadyDucks, duckChipLabel, duckChipTrigger, duckEndLabel, duckTriggerChoiceLabel, duckTriggerChoices, duckTriggerLabel, ducksOnTrack,
  duckTargetChipLabel, duckTargetChoices, ducksFromPad, ducksWithoutPads, ducksWithoutTracks, suggestedDuckTarget, suggestedDuckTrigger, trackOfDuckEnd, withDuckChanged, withTrackDuck, type PadsOf,
} from "./trackDucks";
import { parseKit } from "./kit";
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
    expect(duckTriggerChoices(pad, tracks).map((c) => c.track.name)).toEqual(["Kick", "Bass"]);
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

describe("a duck on one pad of a kit", () => {
  const kitText = 'kit {\n  C2: pad("Kick", kick(0.72)),\n  F#2: pad("Closed hat", hat(0.035)),\n}';
  const drums = track(4, "Drums", { instrument: kitText });
  const song = [drums, bass, pad];
  const padsOf: PadsOf = (t) => parseKit(t.instrument)?.pads ?? [];

  it("lists each pad of a kit under its track", () => {
    expect(duckTriggerChoices(pad, song, padsOf).map((c) => duckTriggerChoiceLabel(c, padsOf)))
      .toEqual(["Drums", "Drums ▸ Kick", "Drums ▸ Closed hat", "Bass"]);
  });

  it("suggests the pad on the kick's row", () => {
    expect(suggestedDuckTrigger(pad, song, padsOf)).toEqual({ track: drums, pad: 36 });
    expect(suggestedDuckTrigger(pad, [bass, pad], padsOf)).toBeUndefined();
  });

  it("suggests no pad of the track being ducked", () => {
    expect(suggestedDuckTrigger(drums, song, padsOf)).toBeUndefined();
  });

  it("keeps the pad's pitch, and is not the same duck as the whole track", () => {
    const ducks = withTrackDuck([], pad, drums, 36);
    expect(ducks).toEqual([{ trigger: "t_4", target: "t_3", ...NEW_DUCK, modified: true, trigger_pad: 36 }]);
    expect(alreadyDucks(drums, pad, ducks, 36)).toBe(true);
    expect(alreadyDucks(drums, pad, ducks)).toBe(false);
    expect(withTrackDuck(ducks, pad, drums)).toHaveLength(2);
  });

  it("reads as the track and the pad on the chip", () => {
    const [duck] = withTrackDuck([], pad, drums, 36);
    expect(duckChipLabel({ ...duck!, amount_db: -6 }, song, padsOf)).toBe("ducked by Drums · Kick −6 dB");
  });

  it("shows the pad on the chip's short text, because the pad matters more than the kit", () => {
    const [duck] = withTrackDuck([], pad, drums, 36);
    expect(duckChipTrigger(duck!, song, padsOf)).toBe("Kick");
    const [whole] = withTrackDuck([], pad, drums);
    expect(duckChipTrigger(whole!, song, padsOf)).toBe("Drums");
  });

  it("follows a renamed pad and a renamed track, because it keeps the pitch and the track id", () => {
    const [duck] = withTrackDuck([], pad, drums, 36);
    const renamed = track(4, "Beat", { instrument: kitText.replace('"Kick"', '"Big kick"') });
    expect(duckTriggerLabel(duck!, [renamed, pad], padsOf)).toBe("Beat · Big kick");
  });

  it("reads a pad without a name by its pitch", () => {
    const unnamed = track(4, "Drums", { instrument: "kit {\n  C2: kick(0.72),\n}" });
    const [duck] = withTrackDuck([], pad, unnamed, 36);
    expect(duckTriggerLabel(duck!, [unnamed, pad], padsOf)).toBe("Drums · C2");
  });

  it("is dropped when the kit loses the pad, like a duck on a removed track", () => {
    const ducks = [...withTrackDuck([], pad, drums, 36), ...withTrackDuck([], pad, drums, 42), ...withTrackDuck([], bass, drums)];
    const noKick = track(4, "Drums", { instrument: 'kit {\n  F#2: pad("Closed hat", hat(0.035)),\n}' });
    expect(ducksWithoutPads(ducks, [noKick, bass, pad], padsOf, () => false)).toEqual([ducks[1], ducks[2]]);
  });

  it("is dropped when the kit is replaced by another sound", () => {
    const ducks = withTrackDuck([], pad, drums, 36);
    expect(ducksWithoutPads(ducks, [track(4, "Drums", { instrument: "saw(@pitch)" }), pad], padsOf, () => false)).toEqual([]);
  });

  it("stays while the kit's text cannot be read, so a half-typed kit loses nothing", () => {
    const ducks = withTrackDuck([], pad, drums, 36);
    const typing = track(4, "Drums", { instrument: "kit {\n  C2: pad(\"Kick\"" });
    expect(ducksWithoutPads(ducks, [typing, pad], padsOf, () => true)).toEqual(ducks);
  });
});

describe("ducks seen from a kit's pad", () => {
  const drums = track(4, "Drums");
  const ducks: Duck[] = [
    { trigger: "t_4", trigger_pad: 36, target: "t_2", amount_db: -8 },
    { trigger: "t_4", target: "t_3", amount_db: -4 },
    { trigger: "Drums", trigger_pad: 36, target: "t_3", amount_db: -3 },
    { trigger: "t_4", trigger_pad: 42, target: "t_2", amount_db: -2 },
  ];

  it("finds the ducks that listen to one pad, by the track's id or name", () => {
    expect(ducksFromPad(drums, 36, ducks).map(({ index }) => index)).toEqual([0, 2]);
    expect(ducksFromPad(drums, 38, ducks)).toEqual([]);
  });

  it("names the target on the trigger's side", () => {
    expect(duckTargetChipLabel(ducks[0]!, [drums, bass, pad])).toBe("ducks Bass −8 dB");
  });

  it("offers every other track but a folder as a target", () => {
    expect(duckTargetChoices(kick, tracks).map((t) => t.name)).toEqual(["Bass", "Pad"]);
  });

  it("suggests a track whose name reads as a bass", () => {
    const named = (name: string) => track(7, name);
    for (const name of ["Bass", "Sub bass", "Bassline", "808", "Sub"]) expect(suggestedDuckTarget(drums, [drums, pad, named(name)])?.name).toBe(name);
    for (const name of ["Subtle pad", "Lead", "Keys"]) expect(suggestedDuckTarget(drums, [drums, pad, named(name)])).toBeUndefined();
    expect(suggestedDuckTarget(bass, [bass, drums])).toBeUndefined();
  });
});

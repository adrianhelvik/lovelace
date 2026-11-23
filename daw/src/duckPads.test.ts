import { describe, expect, it } from "vitest";
import { padsOfSession, withoutDucksOnMissingPads } from "./duckPads";
import { printKit, removePad, parseKit, updatePad } from "./kit";
import type { Session } from "./types";

const kitText = 'kit {\n  C2: pad("Kick", kick(0.72)),\n  F#2: pad("Closed hat", hat(0.035)),\n}';

/** A Drums track that plays its kit through a phrase's sound, and a Pad that
 *  the kick pad ducks. */
function song(kit = kitText): Session {
  return {
    bpm: 120,
    time_signature: [4, 4],
    tracks: [
      { id: 1, name: "Drums", instrument: "sine(@pitch)", clips: [{ id: 10, start_bars: 0, length_bars: 1, notes: [], pattern_id: 7 }] },
      { id: 2, name: "Pad", instrument: "saw(@pitch)", clips: [] },
    ],
    patterns: [{ id: 7, instrument_id: 3, notes: [], length_beats: 4 }],
    instruments: [{ id: 3, name: "Kit", expression: kit, kind: "drums" }],
    ducks: [{ trigger: "t_1", trigger_pad: 36, target: "t_2", amount_db: -6, modified: true }],
  } as unknown as Session;
}

describe("the pads of a song's kits", () => {
  it("reads the kit a track plays through its phrases", () => {
    const s = song();
    expect(padsOfSession(s)(s.tracks[0]!).map((p) => [p.pitch, p.name])).toEqual([[36, "Kick"], [42, "Closed hat"]]);
    expect(padsOfSession(s)(s.tracks[1]!)).toEqual([]);
  });
});

describe("a sound change and the ducks on its pads", () => {
  it("keeps the duck when the pad is renamed", () => {
    const renamed = printKit(updatePad(parseKit(kitText)!, 36, { name: "Big kick" }));
    const s = song(renamed);
    expect(withoutDucksOnMissingPads(s)).toBe(s);
  });

  it("drops the duck when the pad is removed", () => {
    const s = song(printKit(removePad(parseKit(kitText)!, 36)));
    expect(withoutDucksOnMissingPads(s).ducks).toEqual([]);
  });

  it("keeps the duck while the kit's text cannot be read", () => {
    const s = song('kit {\n  C2: pad("Kick"');
    expect(withoutDucksOnMissingPads(s)).toBe(s);
  });
});

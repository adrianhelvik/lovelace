import { describe, expect, it } from "vitest";
import { busChipLabel, busLevelDb, busRouteDescription, busesFedBy, tracksFeeding } from "./busRouting";
import type { Bus, Track } from "./types";

const kick: Track = { id: 1, name: "Kick", instrument: "sine()", clips: [] };
const lead: Track = { id: 5, name: "Lead", instrument: "saw()", clips: [], sends: [{ bus: "verb" }] };
const group: Track = { id: 9, name: "Drums", instrument: "", clips: [], is_group: true };
const kickBus: Bus = { id: 1, name: "kick_bus", inputs: [1, 9], effects: [] };
const verb: Bus = { id: 2, name: "verb", inputs: [], effects: [{ kind: "reverb", params: [0.7, 0.3, 0.2] }, { kind: "lpf", params: [2000, 0.2], enabled: false }] };

describe("bus routing", () => {
  it("finds the buses a track feeds through inputs and through sends", () => {
    expect(busesFedBy(kick, [kickBus, verb]).map((bus) => bus.name)).toEqual(["kick_bus"]);
    expect(busesFedBy(lead, [kickBus, verb]).map((bus) => bus.name)).toEqual(["verb"]);
  });

  it("lists the tracks that feed a bus, without group tracks", () => {
    expect(tracksFeeding(kickBus, [kick, lead, group]).map((track) => track.name)).toEqual(["Kick"]);
    expect(tracksFeeding(verb, [kick, lead, group]).map((track) => track.name)).toEqual(["Lead"]);
  });

  it("counts only the effects that are on in the chip label", () => {
    expect(busChipLabel(verb)).toBe("→ verb · 1 fx");
    expect(busChipLabel(kickBus)).toBe("→ kick_bus");
  });

  it("reads a bus with no master mix entry as 0 dB", () => {
    expect(busLevelDb(kickBus, [])).toBe(0);
    expect(busLevelDb(verb, [{ bus: "verb", gain_db: -3 }])).toBe(-3);
  });
});

describe("a bus duck that names a track", () => {
  it("says the track by its name", () => {
    const lines = busRouteDescription(verb, [{ trigger: "t_1", target: "verb", amount_db: -6 }, { trigger: "verb", target: "t_5", amount_db: -3 }], [kick, lead]);
    expect(lines).toContain("Kick ducks verb by −6 dB when it plays.");
    expect(lines).toContain("verb ducks Lead by −3 dB.");
  });
});

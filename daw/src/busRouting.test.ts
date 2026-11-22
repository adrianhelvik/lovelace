import { describe, expect, it } from "vitest";
import { BUS_FLOOR_DB, busChipLabel, busFaderGain, busLevelDb, busLevelFromFaderGain, busNameFromText, busRouteDescription, busesFedBy, newBus, playsStraightToMaster, renameBus, tracksFeeding } from "./busRouting";
import type { Bus, Session, Track } from "./types";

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

describe("a send is a copy", () => {
  it("plays a track that only sends to a bus straight into the master", () => {
    const buses: Bus[] = [{ id: 1, name: "verb", inputs: [] }];
    expect(playsStraightToMaster({ id: 1, name: "Lead", instrument: "saw()", clips: [], sends: [{ bus: "verb" }] }, buses)).toBe(true);
  });

  it("plays a bus input only through its bus", () => {
    const buses: Bus[] = [{ id: 1, name: "drums", inputs: [1] }];
    expect(playsStraightToMaster({ id: 1, name: "Kick", instrument: "kick()", clips: [] }, buses)).toBe(false);
  });

  it("says a send-only bus gets a copy and the track keeps its own path", () => {
    expect(busRouteDescription(verb, [], [], true)).toContain("This track keeps its own path and sends a copy to verb.");
    expect(busRouteDescription(verb, [], [])).toContain("This track plays through verb.");
  });
});

describe("renameBus", () => {
  it("moves the master mix, the sends and the ducks to the new name", () => {
    const s: Session = {
      bpm: 120, time_signature: [4, 4],
      tracks: [{ id: 1, name: "Lead", instrument: "saw()", clips: [], sends: [{ bus: "verb", gain_db: -6 }] }],
      buses: [{ id: 1, name: "verb", inputs: [] }],
      master_mix: [{ bus: "verb", gain_db: -3 }],
      ducks: [{ trigger: "t_1", target: "verb", amount_db: -4 }],
    };
    const next = renameBus(s, 1, "hall");
    expect(next.buses![0]!.name).toBe("hall");
    expect(next.master_mix).toEqual([{ bus: "hall", gain_db: -3 }]);
    expect(next.tracks[0]!.sends![0]!.bus).toBe("hall");
    expect(next.ducks![0]!.target).toBe("hall");
  });
});

describe("bus names", () => {
  it("calls a new bus Bus and a number, and skips a number another bus has", () => {
    expect(newBus([]).name).toBe("Bus1");
    expect(newBus([{ id: 1, name: "verb", inputs: [] }]).name).toBe("Bus2");
    expect(newBus([{ id: 1, name: "Bus2", inputs: [] }]).name).toBe("Bus3");
  });

  it("turns spaces into underscores and drops signs the song text cannot hold", () => {
    expect(busNameFromText("  Vocal verb ")).toBe("Vocal_verb");
    expect(busNameFromText("Drums & perc!")).toBe("Drums_perc");
    expect(busNameFromText("Rüm")).toBe("Rüm");
  });

  it("refuses a name the song text would read as something else", () => {
    expect(busNameFromText("")).toBeNull();
    expect(busNameFromText("!!")).toBeNull();
    expect(busNameFromText("2nd")).toBeNull();
    expect(busNameFromText("bus")).toBeNull();
    expect(busNameFromText("master")).toBeNull();
    expect(busNameFromText("A4")).toBeNull();
    expect(busNameFromText("C#4")).toBeNull();
    expect(busNameFromText("t_3")).toBeNull();
  });

  it("keeps the session when the new name does not fit, and cleans one that does", () => {
    const s: Session = { bpm: 120, time_signature: [4, 4], tracks: [], buses: [{ id: 1, name: "verb", inputs: [] }] };
    expect(renameBus(s, 1, "bus")).toBe(s);
    expect(renameBus(s, 1, "Big hall").buses![0]!.name).toBe("Big_hall");
  });
});

describe("bus fader levels", () => {
  it("goes from dB to fader gain and back", () => {
    expect(busFaderGain(0)).toBe(1);
    expect(busLevelFromFaderGain(busFaderGain(-6))).toBe(-6);
    expect(busLevelFromFaderGain(10 ** (-3.04 / 20))).toBe(-3);
  });

  it("treats the floor as silence both ways", () => {
    expect(busFaderGain(BUS_FLOOR_DB)).toBe(0);
    expect(busLevelFromFaderGain(0)).toBe(BUS_FLOOR_DB);
  });
});

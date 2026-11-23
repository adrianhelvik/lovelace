// @vitest-environment jsdom
import { describe, expect, it } from "vitest";
import { resolveAutomationLane } from "./automationLane";
import { curveTargets } from "./curveTargets";
import type { Track } from "./types";

const track: Track = {
  id: 1, name: "Pad", instrument: "sine(@pitch)", clips: [],
  automation: { volume: [{ beat: 0, value: 0.5 }, { beat: 4, value: 1 }] },
  macros: [{ name: "Brightness", value: 0.5, targets: [] }] as unknown as Track["macros"],
  effects: [{ kind: "reverb", params: [0.6, 0.5, 0.3], param_automation: { 2: [{ beat: 0, value: 0.1 }, { beat: 8, value: 0.6 }] } }] as unknown as Track["effects"],
};
const sound = "saw(@pitch) -> adsr(0.01, 0.2, 0.7, 0.3) -> chorus(0.5, 4, 0.35)";

describe("the values a curve can set on a track", () => {
  it("lists the mix, the macros, the sound's effects and the track's effects, and which have a curve", () => {
    const targets = curveTargets(track, sound);
    expect(targets.slice(0, 3).map((t) => [t.label, t.hasCurve])).toEqual([["Volume", true], ["Pan", false], ["Brightness", false]]);
    expect(targets.filter((t) => t.group === "Sound").map((t) => t.label)[0]).toMatch(/^Chorus · /);
    expect(targets.find((t) => t.key === "fx:0:2")).toMatchObject({ group: "Effects", hasCurve: true });
  });

  it("only lists values whose curve the lane can show", () => {
    for (const target of curveTargets(track, sound)) {
      expect(resolveAutomationLane(track, target.key, sound), target.key).not.toBeNull();
    }
  });
});

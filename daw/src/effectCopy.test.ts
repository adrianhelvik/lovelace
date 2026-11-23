// @vitest-environment jsdom
import { beforeEach, describe, expect, it } from "vitest";
import { createDefaultEffect } from "./effects";
import { clearCopiedEffects, copiedEffects, copyEffects, effectDestinations, pasteEffects } from "./effectCopy";
import type { EffectSpec, Session } from "./types";

const fx = (kind: string, extra: Partial<EffectSpec> = {}): EffectSpec => ({ ...createDefaultEffect(kind), ...extra });

function song(): Session {
  return {
    bpm: 120, time_signature: [4, 4],
    tracks: [
      { id: 1, name: "Lead", instrument: "saw(@pitch)", clips: [], effects: [fx("lpf"), fx("compress", { enabled: false })] },
      { id: 2, name: "Bass", instrument: "saw(@pitch)", clips: [], effects: [fx("delay")] },
    ],
    buses: [{ id: 4, name: "Reverb", inputs: [], effects: [] }],
    master_effects: [],
  };
}

beforeEach(() => clearCopiedEffects());

describe("copying effects", () => {
  it("pastes copies after the effects a track already has", () => {
    copyEffects(song().tracks[0]!.effects!);
    const next = pasteEffects(song(), { kind: "track", trackId: 2 }, copiedEffects()!);
    expect(next.tracks[1]!.effects!.map((e) => e.kind)).toEqual(["delay", "lpf", "compress"]);
    expect(next.tracks[1]!.effects![2]!.enabled).toBe(false);
  });

  it("pastes on a bus and on the master", () => {
    copyEffects([fx("reverb")]);
    const onBus = pasteEffects(song(), { kind: "bus", busId: 4 }, copiedEffects()!);
    expect(onBus.buses![0]!.effects!.map((e) => e.kind)).toEqual(["reverb"]);
    const onMaster = pasteEffects(song(), { kind: "master" }, copiedEffects()!);
    expect(onMaster.master_effects!.map((e) => e.kind)).toEqual(["reverb"]);
  });

  it("keeps the copy apart from the effect it came from", () => {
    const source = fx("lpf");
    copyEffects([source]);
    source.params[0] = 123;
    expect(copiedEffects()![0]!.params[0]).not.toBe(123);
  });

  it("leaves curves behind", () => {
    copyEffects([fx("lpf", { param_automation: { 0: [{ beat: 0, value: 1 }] } as EffectSpec["param_automation"] })]);
    expect(copiedEffects()![0]!.param_automation).toBeUndefined();
  });

  it("has nothing to paste before a copy", () => {
    expect(copiedEffects()).toBeNull();
  });

  it("lists every other track, every bus and the master as places to copy to", () => {
    expect(effectDestinations(song(), { kind: "track", trackId: 1 }).map((d) => d.label)).toEqual(["Bass", "Bus Reverb", "Master"]);
    expect(effectDestinations(song(), { kind: "master" }).map((d) => d.label)).toEqual(["Lead", "Bass", "Bus Reverb"]);
  });
});

describe("linking effects", () => {
  it("says which tracks now share effects, and what that means", async () => {
    const { linkedNotice } = await import("./effectCopy");
    expect(linkedNotice(["Lead", "Kick"])).toBe("Lead and Kick now share one set of effects. A change on one changes all of them.");
  });
});

describe("copying an effect with a modulator", () => {
  it("keeps the modulator in the copy", () => {
    const lfo = { source: { kind: "lfo" as const, rate: { beats: 1 }, shape: "sine" as const, phase: 0, free: false }, targets: [{ param: 0, amount: 1 }] };
    copyEffects([fx("lpf", { modulators: [lfo] })]);
    expect(copiedEffects()![0]!.modulators).toEqual([lfo]);
  });
});

import { describe, expect, it } from "vitest";
import {
  addModulator, addModulatorTarget, effectAtModEnd, followChoices, modAmountUnit, modRange, modulatorsOn, newModSource,
  noteLengthOfRate, rateInBeats, rateInHz, removeModulator, removeModulatorTarget, setModulatorAmount, setModulatorSource,
} from "./modulators";
import type { EffectSpec, Modulator, Session } from "./types";

const lfo = (amount: number, param = 0): Modulator => ({ source: newModSource("lfo"), targets: [{ param, amount }] });
const lpf = (modulators: Modulator[] = []): EffectSpec => ({ kind: "lpf", params: [800, 0.3, 12], enabled: true, modulators });

describe("the unit of an amount", () => {
  it("moves a frequency in octaves, a level in dB and anything else in percent of its range", () => {
    expect(modAmountUnit("lpf", 0)).toBe("oct");
    expect(modAmountUnit("gain", 0)).toBe("db");
    expect(modAmountUnit("limit", 0)).toBe("db");
    expect(modAmountUnit("lpf", 1)).toBe("%");
    // A Hz value that reaches 0 cannot move by ratio.
    expect(modAmountUnit("compress", 7)).toBe("%");
  });

  it("gives no unit to a choice, to the phaser's stages, or to an unknown value", () => {
    expect(modAmountUnit("lpf", 2)).toBeNull();
    expect(modAmountUnit("delay", 3)).toBeNull();
    expect(modAmountUnit("phaser", 2)).toBeNull();
    expect(modAmountUnit("phaser", 1)).toBe("%");
    expect(modAmountUnit("lpf", 9)).toBeNull();
    expect(modAmountUnit("no_such_effect", 0)).toBeNull();
  });
});

describe("the range a value moves over", () => {
  it("spreads an LFO by its amount in octaves both ways from the value", () => {
    expect(modRange(lpf([lfo(1)]), 0)).toEqual({ low: 400, high: 1600 });
    expect(modRange(lpf([lfo(-1)]), 0)).toEqual({ low: 400, high: 1600 });
  });

  it("moves a level by dB and other values by percent of the range", () => {
    const gain: EffectSpec = { kind: "gain", params: [-6], modulators: [lfo(6)] };
    expect(modRange(gain, 0)).toEqual({ low: -12, high: 0 });
    const res = lpf([lfo(-25, 1)]);
    expect(modRange(res, 1)!.low).toBeCloseTo(0.05);
    expect(modRange(res, 1)!.high).toBeCloseTo(0.55);
  });

  it("keeps the range inside the value's own range", () => {
    expect(modRange(lpf([lfo(6)]), 0)).toEqual({ low: 20, high: 18000 });
  });

  it("moves a followed value one way only, from the value to its amount", () => {
    const follow: Modulator = { source: { kind: "follow", track: 2, attack_ms: 10, release_ms: 150 }, targets: [{ param: 0, amount: -1 }] };
    expect(modRange(lpf([follow]), 0)).toEqual({ low: 400, high: 800 });
  });

  it("adds the swings of several modulators on one value", () => {
    expect(modRange(lpf([lfo(1), lfo(1)]), 0)).toEqual({ low: 200, high: 3200 });
  });

  it("is null for a value no modulator moves", () => {
    expect(modRange(lpf([lfo(1)]), 1)).toBeNull();
    expect(modRange(lpf(), 0)).toBeNull();
  });
});

describe("the effect at the ends of its swing", () => {
  it("sets each moved value to where the sources at their lowest and highest put it", () => {
    const both: Modulator = { source: newModSource("lfo"), targets: [{ param: 0, amount: 1 }, { param: 1, amount: -25 }] };
    const effect = lpf([both]);
    expect(effectAtModEnd(effect, "low").params[0]).toBe(400);
    expect(effectAtModEnd(effect, "low").params[1]).toBeCloseTo(0.55);
    expect(effectAtModEnd(effect, "high").params[0]).toBe(1600);
    expect(effectAtModEnd(effect, "high").params[1]).toBeCloseTo(0.05);
    expect(effectAtModEnd(effect, "high").params[2]).toBe(12);
  });
});

describe("edits", () => {
  it("adds an LFO at a quarter note, sine, with a modest amount for the value's unit", () => {
    const effect = addModulator(lpf(), 0);
    expect(effect.modulators).toEqual([{ source: { kind: "lfo", rate: { beats: 1 }, shape: "sine", phase: 0, free: false }, targets: [{ param: 0, amount: 1 }] }]);
    expect(addModulator(lpf(), 1).modulators![0]!.targets).toEqual([{ param: 1, amount: 25 }]);
    expect(addModulator({ kind: "gain", params: [0] }, 0).modulators![0]!.targets).toEqual([{ param: 0, amount: 6 }]);
  });

  it("adds nothing to a value that cannot take a modulator", () => {
    const effect = lpf();
    expect(addModulator(effect, 2)).toBe(effect);
  });

  it("points one modulator at another value, with that value's own amount", () => {
    const effect = addModulatorTarget(lpf([lfo(1)]), 0, 1);
    expect(effect.modulators![0]!.targets).toEqual([{ param: 0, amount: 1 }, { param: 1, amount: 25 }]);
    expect(addModulatorTarget(effect, 0, 1)).toBe(effect);
    expect(addModulatorTarget(effect, 0, 2)).toBe(effect);
  });

  it("changes one amount and leaves the rest", () => {
    const effect = setModulatorAmount(addModulatorTarget(lpf([lfo(1)]), 0, 1), 0, 1, -40);
    expect(effect.modulators![0]!.targets).toEqual([{ param: 0, amount: 1 }, { param: 1, amount: -40 }]);
  });

  it("changes the source and keeps the values it moves", () => {
    const effect = setModulatorSource(lpf([lfo(2)]), 0, { kind: "steps", rate: { beats: 0.25 }, values: [1, 0] });
    expect(effect.modulators).toEqual([{ source: { kind: "steps", rate: { beats: 0.25 }, values: [1, 0] }, targets: [{ param: 0, amount: 2 }] }]);
  });

  it("removes a modulator when its last value goes", () => {
    const two = addModulatorTarget(lpf([lfo(1)]), 0, 1);
    expect(removeModulatorTarget(two, 0, 0).modulators).toEqual([{ ...two.modulators![0]!, targets: [{ param: 1, amount: 25 }] }]);
    expect(removeModulatorTarget(removeModulatorTarget(two, 0, 0), 0, 1).modulators).toBeUndefined();
    expect(removeModulator(lpf([lfo(1), lfo(2)]), 0).modulators).toEqual([lfo(2)]);
    expect(removeModulator(lpf([lfo(1)]), 0).modulators).toBeUndefined();
  });

  it("lists the modulators on one value with their places in the effect", () => {
    const effect = lpf([lfo(1, 1), lfo(2, 0), { source: newModSource("lfo"), targets: [{ param: 1, amount: 5 }, { param: 0, amount: 3 }] }]);
    expect(modulatorsOn(effect, 0).map((m) => m.index)).toEqual([1, 2]);
  });
});

describe("rates", () => {
  it("turns a note length into Hz at the song's tempo and back", () => {
    expect(rateInHz({ beats: 1 }, 120)).toBe(2);
    expect(rateInBeats({ hz: 2 }, 120)).toBe(1);
    expect(rateInBeats({ hz: 1.9 }, 120)).toBe(1);
  });

  it("names a note length as a musician writes it", () => {
    expect(noteLengthOfRate(1)).toBe("1/4");
    expect(noteLengthOfRate(1.5)).toBe("1/4 dotted");
    expect(noteLengthOfRate(16)).toBe("4/1");
    expect(noteLengthOfRate(1.25)).toBeNull();
  });
});

describe("what a follower can follow", () => {
  const song = {
    bpm: 120, time_signature: [4, 4],
    tracks: [{ id: 1, name: "Kick", instrument: "", clips: [] }, { id: 2, name: "Pad", instrument: "", clips: [] }],
    buses: [{ id: 1, name: "Drums", inputs: [1], effects: [] }, { id: 2, name: "Verb", inputs: [], effects: [] }],
  } as unknown as Session;

  it("lists every track and bus by name except the one the effect is on", () => {
    expect(followChoices(song, { kind: "track", trackId: 2 })).toEqual({ tracks: [{ id: 1, name: "Kick" }], buses: ["Drums", "Verb"] });
    expect(followChoices(song, { kind: "bus", busId: 1 })).toEqual({ tracks: [{ id: 1, name: "Kick" }, { id: 2, name: "Pad" }], buses: ["Verb"] });
    expect(followChoices(song, { kind: "master" }).tracks).toHaveLength(2);
  });
});

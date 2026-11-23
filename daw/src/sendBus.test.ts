import { describe, expect, it } from "vitest";
import { EFFECT_CHAIN_MIME, EFFECT_MIME } from "./effects";
import { NEW_SEND_DB, droppedEffects, freeBusName, newBusEffect, newEffectFor, sendToNewBus, formatSendDb } from "./sendBus";
import type { Session } from "./types";

function song(): Session {
  return {
    bpm: 120, time_signature: [4, 4],
    tracks: [{ id: 1, name: "Lead", instrument: "saw(@pitch)", clips: [] }],
    buses: [{ id: 1, name: "Reverb", inputs: [], effects: [] }],
  };
}

describe("send buses", () => {
  it("starts a reverb or a delay on a bus fed by sends fully wet", () => {
    expect(newBusEffect("reverb", true).params[2]).toBe(1);
    expect(newBusEffect("delay", true).params[2]).toBe(1);
    expect(newBusEffect("reverb", false).params[2]).toBe(0.3);
    expect(newBusEffect("lpf", true)).toEqual(newBusEffect("lpf", false));
  });

  it("uses one rule for a new effect on any place: fully wet only on a bus that sends feed", () => {
    const fed: Session = { ...song(), tracks: [{ ...song().tracks[0]!, sends: [{ bus: "Reverb", gain_db: -12 }] }] };
    expect(newEffectFor(fed, { kind: "bus", busId: 1 }, "reverb").params[2]).toBe(1);
    expect(newEffectFor(song(), { kind: "bus", busId: 1 }, "reverb").params[2]).toBe(0.3);
    expect(newEffectFor(fed, { kind: "track", trackId: 1 }, "reverb").params[2]).toBe(0.3);
    expect(newEffectFor(fed, { kind: "master" }, "reverb").params[2]).toBe(0.3);
  });

  it("starts an effect dropped from the Sounds browser on a send bus fully wet, and keeps a saved chain's values", () => {
    const fed: Session = { ...song(), tracks: [{ ...song().tracks[0]!, sends: [{ bus: "Reverb", gain_db: -12 }] }] };
    const bus = { kind: "bus", busId: 1 } as const;
    const one = { getData: (type: string) => (type === EFFECT_MIME ? "delay" : "") } as unknown as DataTransfer;
    expect(droppedEffects(fed, bus, one)![0]!.params[2]).toBe(1);
    const saved = [{ kind: "reverb", params: [0.5, 0.5, 0.4], enabled: true }];
    const chain = { getData: (type: string) => (type === EFFECT_CHAIN_MIME ? JSON.stringify(saved) : "") } as unknown as DataTransfer;
    expect(droppedEffects(fed, bus, chain)![0]!.params).toEqual([0.5, 0.5, 0.4]);
  });

  it("makes a reverb send: a bus called Reverb, numbered when taken, with a wet reverb, and a send at −12 dB", () => {
    const next = sendToNewBus(song(), 1, "reverb");
    const bus = next.buses![1]!;
    expect(bus.name).toBe("Reverb2");
    expect(bus.effects!.map((fx) => fx.kind)).toEqual(["reverb"]);
    expect(bus.effects![0]!.params[2]).toBe(1);
    expect(next.tracks[0]!.sends).toEqual([{ bus: "Reverb2", gain_db: NEW_SEND_DB, modified: true }]);
    expect(NEW_SEND_DB).toBe(-12);
  });

  it("makes a delay send and an empty bus", () => {
    expect(sendToNewBus(song(), 1, "delay").buses![1]!.name).toBe("Delay");
    const empty = sendToNewBus(song(), 1, "empty").buses![1]!;
    expect(empty.effects).toEqual([]);
  });

  it("numbers a taken name", () => {
    expect(freeBusName([{ id: 1, name: "Delay" }, { id: 2, name: "Delay2" }] as never, "Delay")).toBe("Delay3");
  });

  it("writes a send level with its sign", () => {
    expect(formatSendDb(-12)).toBe("−12.0");
    expect(formatSendDb(3)).toBe("+3.0");
    expect(formatSendDb(-60)).toBe("−∞");
  });
});

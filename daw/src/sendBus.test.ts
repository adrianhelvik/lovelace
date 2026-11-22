import { describe, expect, it } from "vitest";
import { NEW_SEND_DB, freeBusName, newBusEffect, sendToNewBus, formatSendDb } from "./sendBus";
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

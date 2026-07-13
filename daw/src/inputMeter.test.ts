import { describe, it, expect } from "vitest";
import {
  meterFillFraction,
  meterIsClipping,
  inputLevelDb,
  decayLevel,
  meterActive,
  backendMeterActive,
  monitoringEffective,
  activeInputDevice,
} from "./inputMeter";
import type { InputDevice } from "./project";

describe("meterFillFraction", () => {
  it("sqrt-maps linear level to a 0..1 fill", () => {
    expect(meterFillFraction(0)).toBe(0);
    expect(meterFillFraction(0.25)).toBeCloseTo(0.5, 9);
    expect(meterFillFraction(1)).toBe(1);
  });
  it("clamps to [0, 1] for silence and over-unity peaks", () => {
    expect(meterFillFraction(-1)).toBe(0);
    expect(meterFillFraction(4)).toBe(1);
  });
});

describe("meterIsClipping", () => {
  it("warns at/above the danger threshold, not below", () => {
    expect(meterIsClipping(0.5)).toBe(false);
    expect(meterIsClipping(0.98)).toBe(false);
    expect(meterIsClipping(0.99)).toBe(true);
    expect(meterIsClipping(1.2)).toBe(true);
  });
});

describe("inputLevelDb", () => {
  it("reports 0 dBFS at unity and negative below it", () => {
    expect(inputLevelDb(1)).toBe("+0.0");
    expect(inputLevelDb(0.5)).toBe("-6.0");
  });
  it("is −∞ at silence", () => {
    expect(inputLevelDb(0)).toBe("−∞");
    expect(inputLevelDb(1e-5)).toBe("−∞");
  });
});

describe("decayLevel", () => {
  it("rises instantly to a new higher peak", () => {
    expect(decayLevel(0.2, 0.9, 0.8)).toBe(0.9);
  });
  it("decays toward silence when the new sample is lower", () => {
    expect(decayLevel(0.8, 0.1, 0.5)).toBeCloseTo(0.4, 9);
  });
  it("holds at the decayed value, never below the new sample", () => {
    // new sample above the decayed previous → new sample wins.
    expect(decayLevel(0.5, 0.3, 0.5)).toBeCloseTo(0.3, 9);
  });
  it("clamps a runaway factor and stays non-negative", () => {
    expect(decayLevel(0.5, 0, 2)).toBe(0.5); // factor clamped to 1
    expect(decayLevel(-1, 0, 0.5)).toBe(0);
  });
});

describe("meter state machine", () => {
  it("polls the meter whenever armed or recording", () => {
    expect(meterActive(false, false)).toBe(false);
    expect(meterActive(true, false)).toBe(true);
    expect(meterActive(false, true)).toBe(true); // fell back to first track
    expect(meterActive(true, true)).toBe(true);
  });
  it("runs the standalone monitor stream only when armed and not recording", () => {
    // During a take the capture stream feeds the level — no separate monitor.
    expect(backendMeterActive(false, false)).toBe(false);
    expect(backendMeterActive(true, false)).toBe(true);
    expect(backendMeterActive(true, true)).toBe(false);
    expect(backendMeterActive(false, true)).toBe(false);
  });
  it("monitoring is audible only when toggled on AND a stream is live", () => {
    // Toggle off → never audible, whatever the stream state.
    expect(monitoringEffective(false, false, false)).toBe(false);
    expect(monitoringEffective(false, true, false)).toBe(false);
    expect(monitoringEffective(false, false, true)).toBe(false);
    // Toggle on but nothing live → the ring stays empty, nothing to hear.
    expect(monitoringEffective(true, false, false)).toBe(false);
    // Toggle on with a live stream (armed or recording) → audible.
    expect(monitoringEffective(true, true, false)).toBe(true);
    expect(monitoringEffective(true, false, true)).toBe(true);
    expect(monitoringEffective(true, true, true)).toBe(true);
  });
});

describe("activeInputDevice", () => {
  const devices: InputDevice[] = [
    { name: "Built-in Microphone", is_default: true },
    { name: "USB Audio", is_default: false },
  ];
  it("keeps the user's choice when it still exists", () => {
    expect(activeInputDevice("USB Audio", devices)).toBe("USB Audio");
  });
  it("falls back to the default when the choice is gone", () => {
    expect(activeInputDevice("Ghost Mic", devices)).toBe("Built-in Microphone");
  });
  it("falls back to the default when nothing is requested", () => {
    expect(activeInputDevice(null, devices)).toBe("Built-in Microphone");
  });
  it("falls back to the first device when none is marked default", () => {
    const noDefault: InputDevice[] = [
      { name: "A", is_default: false },
      { name: "B", is_default: false },
    ];
    expect(activeInputDevice("Ghost", noDefault)).toBe("A");
  });
  it("is null when there are no devices", () => {
    expect(activeInputDevice("Anything", [])).toBe(null);
  });
});

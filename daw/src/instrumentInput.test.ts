import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { instrumentInput } from "./instrumentInput";
import { addUserPreset, INSTRUMENT_PRESETS } from "./presets";

function memoryStorage() {
  const items = new Map<string, string>();
  return {
    getItem: (key: string) => items.get(key) ?? null,
    setItem: (key: string, value: string) => { items.set(key, value); },
  };
}

describe("instrument input", () => {
  beforeEach(() => vi.stubGlobal("window", { localStorage: memoryStorage() }));
  afterEach(() => vi.unstubAllGlobals());

  it("uses the name it receives", () => {
    expect(instrumentInput("saw(@pitch) -> lpf(1200, 0.4)", "Warm lead")).toMatchObject({ name: "Warm lead", kind: "melodic" });
  });

  it("finds the name of a built-in preset", () => {
    const preset = INSTRUMENT_PRESETS[0]!;
    expect(instrumentInput(preset.expression).name).toBe(preset.name);
  });

  it("finds the name of a user preset", () => {
    addUserPreset("My pluck", "tri(@pitch) -> adsr(0.001, 0.1, 0, 0.1)", "");
    expect(instrumentInput("tri(@pitch) -> adsr(0.001, 0.1, 0, 0.1)").name).toBe("My pluck");
  });

  it("calls an unknown sound a custom sound", () => {
    expect(instrumentInput("square(@pitch) -> lpf(321, 0.3)").name).toBe("Custom sound");
  });
});

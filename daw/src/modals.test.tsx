// @vitest-environment jsdom
import { describe, expect, it } from "vitest";
import { render } from "@solidjs/testing-library";
import EffectRack from "./components/EffectRack";
import InstrumentLibrary from "./components/InstrumentLibrary";
import { createDefaultEffect } from "./effects";

describe("modal overlays mount with their content", () => {
  it("EffectRack renders content", () => {
    const { container } = render(() => (
      <EffectRack
        trackName="t"
        trackColor="#fff"
        effects={[createDefaultEffect("lpf"), createDefaultEffect("chorus")]}
        onChangeParams={() => {}}
        onChangeChain={() => {}}
        onAutomateParam={() => {}}
        onClose={() => {}}
      />
    ));
    expect(container.textContent).toContain("Effect Rack");
    expect(container.textContent).toContain("Low-pass filter");
    expect(container.querySelectorAll("input[type=range]").length).toBe(5);
  });

  it("InstrumentLibrary renders content", () => {
    const { container } = render(() => (
      <InstrumentLibrary
        currentExpression="saw(@pitch) -> lpf(800, 0.5) -> adsr(0.005, 0.2, 0.7, 0.2)"
        trackName="t"
        trackColor="#fff"
        onSelect={() => {}}
        onTweakInstrument={() => {}}
        onClose={() => {}}
      />
    ));
    expect(container.textContent).toContain("Instrument Library");
    expect(container.textContent).toContain("Saw Bass");
  });
});

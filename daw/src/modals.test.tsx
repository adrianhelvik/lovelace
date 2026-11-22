// @vitest-environment jsdom
import { describe, expect, it } from "vitest";
import { render } from "@solidjs/testing-library";
import InstrumentLibrary from "./components/InstrumentLibrary";

describe("modal overlays mount with their content", () => {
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
    expect(container.textContent).toContain("Sounds");
    expect(container.textContent).toContain("Saw Bass");
  });
});

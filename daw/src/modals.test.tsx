// @vitest-environment jsdom
import { describe, expect, it } from "vitest";
import { render } from "@solidjs/testing-library";
import InstrumentLibrary from "./components/InstrumentLibrary";

describe("modal overlays mount with their content", () => {
  it("InstrumentLibrary renders content", () => {
    render(() => (
      <InstrumentLibrary
        currentExpression="saw(@pitch) -> lpf(800, 0.5) -> adsr(0.005, 0.2, 0.7, 0.2)"
        trackName="t"
        trackColor="#fff"
        onSelect={() => {}}
        onTweakInstrument={() => {}}
        onClose={() => {}}
      />
    ));
    // The picker shows over the whole window, outside the render container.
    expect(document.body.textContent).toContain("Sounds");
    expect(document.body.textContent).toContain("Saw Bass");
  });
});

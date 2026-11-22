// @vitest-environment jsdom
import { cleanup, render, screen } from "@solidjs/testing-library";
import { afterEach, expect, it, vi } from "vitest";
import { LARGEST_STEP_CELL } from "../stepRow";
import DrumStepRow from "./DrumStepRow";

afterEach(() => { cleanup(); vi.unstubAllGlobals(); });

it("spreads a one-bar phrase's 16 steps over a wide editor, up to the largest cell", () => {
  vi.stubGlobal("ResizeObserver", class { observe() {} disconnect() {} });
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(1000);
  render(() => <DrumStepRow rows={[{ pitch: 36, name: "Kick" }]} notes={[]} totalBeats={4} beatsPerBar={4} gridDenom={4}
    pixelsPerBeat={64} color="red" playheadBeats={0} isPlaying={false} onToggle={() => {}} onVelocity={() => {}} onShowKeys={() => {}} />);
  const cell = screen.getByRole("button", { name: /^Step 1\b/ });
  expect(cell.style.width).toBe(`${LARGEST_STEP_CELL}px`);
});
